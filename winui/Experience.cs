using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Price(string name, string price, string currency, int quantity,
        string period, bool taxable, bool included, string source);
    private readonly StackPanel estimatePage = new() { Spacing = 14 };
    private readonly StackPanel ratesPage = new() { Spacing = 14 };
    private readonly TextBox sourceText = new()
    {
        Header = "Source text", AcceptsReturn = true, Height = 196,
        TextWrapping = TextWrapping.Wrap, PlaceholderText = "One price per line, for example Internet $65 / month"
    };
    private readonly ListView review = new() { MaxHeight = 420, SelectionMode = ListViewSelectionMode.Multiple };
    private readonly TextBlock reviewStatus = new() { TextWrapping = TextWrapping.Wrap };
    private readonly StackPanel reviewTools = new();
    private readonly Border reviewEmpty = RustyUi.Empty("\uE8B5", "Check detected prices here",
        "Choose Find prices, then correct quantities, currencies and billing periods before adding them.");
    private readonly Image scan = new() { MaxHeight = 300, HorizontalAlignment = HorizontalAlignment.Left };
    private readonly Expander sourcePreview = new() { Visibility = Visibility.Collapsed, HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly List<Price> pending = [];
    private JsonElement estimate;
    private long revision;
    private bool dirty;
    private bool saving;
    private bool editing;
    private bool readingImage;
    private bool opening;
    private bool Occupied => saving || editing || readingImage || opening;
    private Func<bool>? rateDraft;
    private bool HasEdits => dirty || rateDraft?.Invoke() == true || pending.Count > 0 || sourceText.Text.Length > 0;
    private JsonElement Doc => estimate.GetProperty("doc");
    private string Currency => Doc.GetProperty("base").ToString();
    private string[] Currencies => estimate.GetProperty("currencies").EnumerateArray().Select(x => x.ToString()).ToArray();

    private static StackPanel Stack(params UIElement[] elements)
    {
        var result = new StackPanel { Spacing = 8 };
        foreach (var item in elements) result.Children.Add(item);
        return result;
    }

    private static TextBlock Note(string text)
    {
        var note = Caption(text);
        note.TextWrapping = TextWrapping.Wrap;
        note.TextTrimming = TextTrimming.None;
        return note;
    }

    private static ComboBox Choice(string header, string[] options, int selected) => new()
    {
        Header = header, ItemsSource = options, SelectedIndex = selected, HorizontalAlignment = HorizontalAlignment.Stretch
    };

    private Button Link(string text, int index) =>
        ActionButton(text, () => { GoTo(index); return Task.CompletedTask; });

    private void BuildPages()
    {
        CanClosePreviewAsync = async () => !Occupied && (!HasEdits ||
            await ConfirmAsync("Discard unsaved work?", "Unsaved estimate changes and pending prices will be lost.", "Discard"));
        ReceivePathsAsync = OpenInput;
        EnableDrop();
        void Command(VirtualKey key, Func<Task> action, VirtualKeyModifiers mods = VirtualKeyModifiers.Control) =>
            AddAccelerator(key, mods, async () => { if (!Occupied) await GuardAsync(action); });
        Command(VirtualKey.O, () => Replace(true));
        Command(VirtualKey.S, () => Save(false));
        Command(VirtualKey.S, () => Save(true), VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift);
        Command(VirtualKey.N, () => EditPrice(-1));
        Command(VirtualKey.I, ChooseImage);
        Command(VirtualKey.F8, CaptureRegion, VirtualKeyModifiers.None);
        Command(VirtualKey.F, FindLine);
        Command(VirtualKey.Enter, () => hostIndex == 1 && pending.Count == 0 ? FindPrices() : Task.CompletedTask);
        estimatePage.Children.Add(Caption("Loading your estimate…"));
        AddPage("Estimate", "\uE8EF", new ScrollViewer { Content = estimatePage }, EnsureEstimate,
            RustyUi.Toolbar(ActionButton("New", () => Replace(false)), ActionButton("Open", () => Replace(true)),
                ActionButton("Save as", () => Save(false)), ActionButton("+ Line", () => EditPrice(-1), true)));
        AddPage("Add prices", "\uE8B5", ImportPage(), EnsureEstimate,
            RustyUi.Toolbar(ActionButton("Capture region  ·  F8", CaptureRegion), ActionButton("Open image", ChooseImage)));
        AddPage("Rates", "\uE895", new ScrollViewer { Content = ratesPage }, EnsureEstimate);
        var conversion = new StackPanel { Spacing = 12 };
        AddPage("Convert", "\uE8AB", new ScrollViewer { Content = conversion }, async () =>
        {
            if (conversion.Children.Count == 0) await BuildConverter(conversion);
        });
    }

    private async Task EnsureEstimate()
    {
        if (estimate.ValueKind == JsonValueKind.Undefined)
            ShowEstimate(await CallAsync(new { op = "estimate" }), false);
    }

    private static string Describe(Price line) =>
        $"{(line.included ? "" : "Excluded  ·  ")}{line.quantity} × {line.currency} {line.price}  ·  {line.period}  ·  {(line.taxable ? "Taxable" : "Tax free")}";

    private void ShowEstimate(JsonElement state, bool changed = true, bool resetRates = false)
    {
        if (state.GetProperty("revision").GetInt64() < revision) return;
        estimate = state;
        revision = state.GetProperty("revision").GetInt64();
        dirty = changed;
        var lines = Doc.GetProperty("items").Deserialize<Price[]>() ?? [];
        if (resetRates) { lineQuery = ""; linePage = 0; }
        lineFilter = null;
        estimatePage.Children.Clear();
        if (state.TryGetProperty("totals", out var totals))
        {
            string Money(string key) => $"{Currency} {totals.GetProperty(key)}";
            Border Amount(string title, string key, string hint)
            {
                var value = RustyUi.Cell(Money(key), numeric: true);
                value.Style = StyleFor("SectionTitle");
                value.FontSize = 20;
                value.IsTextSelectionEnabled = true;
                value.TextWrapping = TextWrapping.Wrap;
                var content = Stack(Caption(title), value, Note(hint));
                content.Spacing = 4;
                return Card(content);
            }
            estimatePage.Children.Add(RustyUi.Tiles(new[] {
                Amount("Monthly equivalent", "monthly", "Excludes one-time costs"),
                Amount("Annual recurring", "recurring", $"One-time costs: {Money("once")}"),
                Amount("First year", "year", $"Includes {Money("tax")} tax")
            }, 195, 3));
        }
        else
        {
            estimatePage.Children.Add(new InfoBar { Title = "Totals paused", Message = state.GetProperty("problem").ToString(),
                IsClosable = false, IsOpen = true, Severity = InfoBarSeverity.Warning });
        }
        int remaining = estimate.GetProperty("remaining").GetInt32();
        var undo = ActionButton("Undo remove", RestoreLine);
        var removed = estimate.GetProperty("restore");
        undo.Visibility = ShowIf(removed.ValueKind == JsonValueKind.Object);
        undo.IsEnabled = remaining > 0;
        if (removed.ValueKind == JsonValueKind.Object) ToolTipService.SetToolTip(undo, $"Restore {removed.GetProperty("name")}");
        var status = RustyUi.Badge("Unsaved");
        status.Visibility = ShowIf(dirty);
        estimatePage.Children.Add(RustyUi.Toolbar(Link("Add prices", 1), ActionButton("Capture  ·  F8", CaptureRegion),
            Link($"Rates  ·  {Doc.GetProperty("tax")}% tax", 2), ActionButton("Copy table", CopyTable),
            ActionButton("Export CSV", () => Save(true)), undo));
        var title = RustyUi.Toolbar(Heading("Line items"),
            RustyUi.Badge($"{lines.Count(line => line.included):N0} of {lines.Length:N0} included"), status);
        if (lines.Length == 0)
            estimatePage.Children.Add(Stack(title, RustyUi.Empty("\uE8EF", "Start a cost comparison",
                "Use + Line for a payment, subscription or credit. Paste several with Add prices, or drop a price image or JSON estimate.")));
        else estimatePage.Children.Add(EstimateLines(lines, title));
        if (remaining == 0) estimatePage.Children.Add(Note("This estimate has 1,000 lines. Remove a line to make room."));
        estimatePage.Children.Add(Note("Ctrl+O Open   ·   Ctrl+N Add line   ·   Ctrl+S Save new JSON   ·   Ctrl+Shift+S Export CSV\nCopied and exported tables include source text for included lines."));
        if (resetRates || rateDraft?.Invoke() != true) BuildRates(lines);
        UpdateSelection();
    }

    private async Task EditPrice(int index, bool importing = false)
    {
        if (Occupied) return;
        editing = true;
        try { await PriceDialog(index, importing); }
        finally { editing = false; }
    }

    private async Task PriceDialog(int index, bool importing)
    {
        await EnsureEstimate();
        long originalRevision = revision;
        Price original = importing ? pending[index] : index < 0
            ? new("", "", Currency, 1, "Once", true, true, "")
            : Doc.GetProperty("items")[index].Deserialize<Price>() ?? throw new InvalidDataException("Line unavailable.");
        var periods = estimate.GetProperty("periods").EnumerateArray().ToArray();
        var name = new TextBox { Header = "Item", Text = original.name, MaxLength = 1024 };
        var amount = new TextBox { Header = "Unit price", Text = original.price, PlaceholderText = "Negative for a credit", MaxLength = 128 };
        var currency = Choice("Currency", Currencies, Array.IndexOf(Currencies, original.currency));
        var quantity = new NumberBox { Header = "Quantity", Minimum = 1, Maximum = 100000, Value = original.quantity,
            SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Compact };
        var period = Choice("Billing", periods.Select(p => p.GetProperty("label").ToString()).ToArray(),
            Array.FindIndex(periods, p => p.GetProperty("id").ToString() == original.period));
        var taxable = new CheckBox { Content = "Taxable", IsChecked = original.taxable };
        var included = new CheckBox { Content = "Include in totals", IsChecked = original.included, Visibility = importing ? Visibility.Collapsed : Visibility.Visible };
        var error = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var panel = Stack(name, RustyUi.Pair(amount, currency, 330, 1.5), RustyUi.Pair(quantity, period, 330),
            RustyUi.Toolbar(taxable, included), error);
        if (original.source.Length > 0)
            panel.Children.Add(new TextBlock { Text = $"Source: {original.source}", TextWrapping = TextWrapping.Wrap });
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = index < 0 ? "New line" : "Edit line",
            Content = new ScrollViewer { Content = panel }, PrimaryButtonText = index < 0 ? "Add line" : "Apply",
            CloseButtonText = "Cancel", SecondaryButtonText = importing ? "Remove suggestion" : index >= 0 ? "Remove" : ""
        };
        while (true)
        {
            var result = await dialog.ShowAsync();
            if (result == ContentDialogResult.Secondary)
            {
                if (importing)
                {
                    var selected = SelectedPrices().Where(i => i != index).Select(i => i > index ? i - 1 : i).ToArray();
                    pending.RemoveAt(index);
                    PopulateReview(selected);
                    return;
                }
                if (await ConfirmAsync("Remove this line?", Describe(original), "Remove"))
                    ShowEstimate(await CallAsync(new { op = "remove", revision = originalRevision, index }));
                return;
            }
            if (result != ContentDialogResult.Primary) return;
            if (quantity.Value != Math.Truncate(quantity.Value) || !double.IsFinite(quantity.Value))
            {
                error.Text = "Enter a whole quantity.";
                continue;
            }
            var item = new Price(name.Text.Trim(), amount.Text.Trim(), currency.SelectedItem.ToString() ?? Currency,
                (int)quantity.Value, periods[period.SelectedIndex].GetProperty("id").ToString(), taxable.IsChecked == true,
                included.IsChecked == true, original.source);
            try
            {
                if (importing)
                {
                    await CallAsync(new { op = "review_prices", revision = originalRevision, items = new[] { item } });
                    var selected = SelectedPrices();
                    pending[index] = item;
                    PopulateReview(selected);
                    return;
                }
                ShowEstimate(index < 0 ? await CallAsync(new { op = "add", revision = originalRevision, items = new[] { item } })
                    : await CallAsync(new { op = "edit", revision = originalRevision, index, item }));
                return;
            }
            catch (PreviewException exception) when (!exception.Disconnected) { error.Text = exception.Message; }
        }
    }

    private ScrollViewer ImportPage()
    {
        AutomationProperties.SetName(review, "Choose detected prices to include");
        AutomationProperties.SetName(scan, "Image sent to local OCR");
        sourcePreview.Content = scan;
        review.ItemContainerStyle = StyleFor("ResultItem");
        review.SelectionChanged += (_, _) => UpdateSelection();
        AutomationProperties.SetLiveSetting(reviewStatus, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        var find = ActionButton("Find prices", FindPrices, true);
        var unlock = ActionButton("Edit source", async () =>
        {
            if (Occupied || pending.Count > 0 && !await ConfirmAsync("Edit the source text?", "Discard the current suggestions and any corrections to them?", "Edit text")) return;
            ClearSuggestions();
            sourceText.Focus(FocusState.Programmatic);
        });
        var discard = ActionButton("Clear import", async () =>
        {
            if (!Occupied && await ConfirmAsync("Clear this import?", "Discard the text, image and any pending price corrections?", "Clear")) ClearImport();
        });
        sourceText.RegisterPropertyChangedCallback(TextBox.IsReadOnlyProperty, (_, _) => SetMode());
        void SetMode()
        {
            find.Visibility = ShowIf(!sourceText.IsReadOnly);
            unlock.Visibility = ShowIf(sourceText.IsReadOnly);
        }
        SetMode();
        var source = Card(Stack(Heading("Paste or capture"),
            Note("Drop an image or open one with Ctrl+I. Windows reads it locally. Check the text, then press Ctrl+Enter."),
            sourcePreview, sourceText, RustyUi.Toolbar(find, unlock, discard), CaptureShortcut()));
        reviewTools.Children.Add(RustyUi.Toolbar(ActionButton("Select all", () =>
        {
            review.SelectAll();
            return Task.CompletedTask;
        }), ActionButton("Clear selection", () => { review.SelectedItems.Clear(); return Task.CompletedTask; }),
            ActionButton("Review selected", ReviewPrices, true)));
        var suggestions = Card(Stack(Heading("Suggestions"), reviewEmpty, reviewStatus, reviewTools, review,
            Note("Only selected lines and their source text enter the estimate. Other pending text is not saved.")));
        UpdateSelection();
        return new ScrollViewer { Content = RustyUi.Pair(source, suggestions, 795, .85) };
    }

    private int[] SelectedPrices() => review.SelectedItems.Cast<FrameworkElement>().Select(p => (int)p.Tag).Order().ToArray();

    private void UpdateSelection()
    {
        sourceText.IsReadOnly = pending.Count > 0;
        review.Visibility = reviewTools.Visibility = ShowIf(pending.Count > 0);
        reviewEmpty.Visibility = ShowIf(pending.Count == 0);
        int room = estimate.ValueKind == JsonValueKind.Object ? estimate.GetProperty("remaining").GetInt32() : 0;
        reviewStatus.Text = pending.Count == 0
            ? "Tally never watches the clipboard. Check for IDs or dates mistaken for prices."
            : review.SelectedItems.Count > room ? $"Select at most {room} prices. There are {review.SelectedItems.Count} selected."
            : $"{review.SelectedItems.Count} of {pending.Count} prices selected. Edit suggestions individually or choose Edit source to start over.";
    }

    private void ClearSuggestions()
    {
        pending.Clear();
        review.Items.Clear();
        UpdateSelection();
    }

    private void ClearImport()
    {
        ClearSuggestions();
        sourceText.Text = "";
        sourcePreview.Visibility = Visibility.Collapsed;
        scan.Source = null;
    }

    private async Task FindPrices()
    {
        if (Occupied) return;
        if (pending.Count > 0) { Notify("Use Edit source to change the text or run detection again."); return; }
        editing = true;
        try
        {
            string text = sourceText.Text;
            long version = revision;
            var rows = await CallAsync(new { op = "detect", revision, text });
            if (version != revision || text != sourceText.Text || pending.Count != 0) return;
            pending.AddRange(rows.Deserialize<Price[]>() ?? []);
            PopulateReview(Enumerable.Range(0, pending.Count));
            if (pending.Count == 0) reviewStatus.Text = "No prices found. Check the amounts or paste a line such as Internet $65 / month.";
            else reviewTools.StartBringIntoView();
        }
        finally { editing = false; }
    }

    private async Task ReviewPrices()
    {
        if (Occupied) return;
        if (rateDraft?.Invoke() == true) { GoTo(2); Notify("Apply or undo pending rates before reviewing totals."); return; }
        var items = SelectedPrices().Select(i => pending[i]).ToArray();
        if (items.Length == 0) { Notify("Select at least one price."); return; }
        long version = revision;
        editing = true;
        review.IsEnabled = false;
        try
        {
            var result = await CallAsync(new { op = "review_prices", revision = version, items });
            var similar = result.GetProperty("similar").EnumerateArray().Select(i => i.GetInt32()).ToHashSet();
            var content = Stack(Heading("Estimate after adding"));
            if (result.TryGetProperty("totals", out var totals))
                content.Children.Add(new TextBlock { TextWrapping = TextWrapping.Wrap,
                    Text = $"{Currency} {totals.GetProperty("monthly")} per month   ·   {Currency} {totals.GetProperty("year")} first year\nFirst-year tax: {Currency} {totals.GetProperty("tax")}" });
            else content.Children.Add(new TextBlock { TextWrapping = TextWrapping.Wrap, Text = $"Totals paused: {result.GetProperty("problem")}" });
            if (similar.Count > 0) content.Children.Add(new TextBlock { TextWrapping = TextWrapping.Wrap,
                Text = $"Check {similar.Count} possible repeats against the estimate and earlier selected prices. They will be added too." });
            var list = new ListView { MaxHeight = 210, SelectionMode = ListViewSelectionMode.None,
                ItemsSource = items.Select((item, index) => $"{(similar.Contains(index) ? "Repeat?   " : "")}{item.name}   ·   {Describe(item)}").ToArray() };
            AutomationProperties.SetName(list, "Selected prices and possible repeats");
            content.Children.Add(list);
            content.Children.Add(Note("Adding finishes this import and clears unselected suggestions."));
            var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = $"Add {items.Length} prices?",
                Content = new ScrollViewer { Content = content }, PrimaryButtonText = "Add selected", CloseButtonText = "Back" };
            if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;
            ShowEstimate(await CallAsync(new { op = "add", revision = version, items }));
            ClearImport();
            GoTo(0);
        }
        finally { editing = false; review.IsEnabled = true; }
    }

    private void PopulateReview(IEnumerable<int> selected)
    {
        review.Items.Clear();
        for (int i = 0; i < pending.Count; i++)
        {
            int index = i;
            var item = pending[i];
            var edit = IconButton("\uE70F", $"Edit suggestion {i + 1}: {item.name}");
            edit.Click += async (_, _) => await GuardAsync(() => EditPrice(index, true));
            var summary = RustyUi.Cells((RustyUi.Cell($"{i + 1}. {item.name}"), 1.3),
                (RustyUi.Cell($"{item.currency} {item.price}", numeric: true), 1));
            var details = Stack(summary, RustyUi.Cell($"{item.quantity} × {item.period}  ·  {(item.taxable ? "Taxable" : "Tax free")}", muted: true),
                RustyUi.Cell(item.source, muted: true));
            details.Spacing = 2;
            var row = Row(new Grid(), details, edit);
            string description = $"{item.name}  ·  {Describe(item)}\n{item.source}";
            AutomationProperties.SetName(row, description);
            ToolTipService.SetToolTip(row, description);
            row.Tag = index;
            review.Items.Add(row);
        }
        foreach (int index in selected) review.SelectedItems.Add(review.Items[index]);
        UpdateSelection();
    }

    private async Task ChooseImage()
    {
        if (Occupied) return;
        string? path;
        opening = true;
        try { path = await OpenFileAsync(".png", ".jpg", ".jpeg", ".bmp", ".webp"); }
        finally { opening = false; }
        if (path != null) await OpenInput([path]);
    }

    private Task CaptureRegion() => ReadImage(null);

    private async Task ReadImage(string[]? paths)
    {
        if (Occupied) return;
        bool replace = sourceText.Text.Length != 0 || pending.Count > 0;
        if (paths == null && !await ConfirmAsync("Select prices on screen?",
            "Tally will hide and freeze the desktop in memory. Drag over the prices or press Esc to cancel. Only the selected region goes to local Windows OCR." +
            (replace ? "\n\nA successful read will replace the pending import and its corrections." : ""), "Select region")) return;
        if (paths != null && replace &&
            !await ConfirmAsync("Replace pending text?", "Current suggestions will be cleared once OCR succeeds.", "Read image")) return;
        var before = sourceText.Text;
        readingImage = true;
        try
        {
            await EnsureEstimate();
            Notify("Reading locally with Windows OCR…");
            var read = paths == null
                ? await CallAsync(new { op = "region", owner = Hwnd.ToInt64(), pid = Environment.ProcessId, confirmed = true })
                : await CallAsync(new { op = "read_image", paths });
            if (read.TryGetProperty("cancelled", out _)) { Notify("Capture cancelled. Your draft was kept."); return; }
            using var stream = new MemoryStream(Convert.FromBase64String(read.GetProperty("preview").ToString())).AsRandomAccessStream();
            var bitmap = new BitmapImage();
            await bitmap.SetSourceAsync(stream);
            if (sourceText.Text != before) { Notify("Text changed while reading. Your edits were kept."); return; }
            ClearSuggestions();
            scan.Source = bitmap;
            string name = paths == null ? "Selected region" : Path.GetFileName(paths[0]);
            sourcePreview.Header = $"{name}   ·   {read.GetProperty("width")} × {read.GetProperty("height")}   ·   {read.GetProperty("language")}";
            sourcePreview.Visibility = Visibility.Visible;
            sourcePreview.IsExpanded = true;
            sourceText.Text = read.GetProperty("text").ToString();
            GoTo(1);
            Notify($"Read locally ({read.GetProperty("language")}). Review the text, then find prices.");
        }
        finally
        {
            readingImage = false;
            if (paths == null && !hostClosing && !AppWindow.IsVisible)
            {
                AppWindow.Show();
                Activate();
            }
        }
    }

    private void BuildRates(Price[] lines)
    {
        ratesPage.Children.Clear();
        string initialCurrency = Currency;
        var saved = Doc;
        var currency = Choice("Report in", Currencies, Array.IndexOf(Currencies, Currency));
        var tax = new TextBox { Header = "Tax %  ·  0–100", Text = Doc.GetProperty("tax").ToString(), MaxLength = 40 };
        var fields = new Dictionary<string, TextBox>();
        var ratePanel = Stack(Heading($"Value of one unit in {Currency}"),
            Note("Enter positive rates with up to six decimals. Exchange rates are manual."));
        var used = lines.Where(l => l.included).Select(l => l.currency).ToHashSet();
        foreach (var code in Currencies.Where(c => c != Currency).OrderByDescending(used.Contains))
        {
            var inUse = used.Contains(code);
            var box = new TextBox { MaxLength = 88, PlaceholderText = inUse ? "Required" : "Optional",
                TextAlignment = TextAlignment.Right,
                Text = Doc.GetProperty("rates").TryGetProperty(code, out var value) ? value.ToString() : "" };
            AutomationProperties.SetName(box, $"One {code} in {Currency}");
            fields[code] = box;
            ratePanel.Children.Add(RustyUi.Cells((RustyUi.Cell($"1 {code}"), .7), (box, 1.7),
                (RustyUi.Cell(inUse ? $"{Currency} · In use" : Currency, muted: true), 1.1)));
        }
        rateDraft = () => tax.Text != saved.GetProperty("tax").ToString() ||
            currency.SelectedItem?.ToString() != initialCurrency ||
            fields.Any(f => f.Value.Text != (saved.GetProperty("rates").TryGetProperty(f.Key, out var v) ? v.ToString() : ""));
        var rateCard = Card(ratePanel);
        var resetNotice = RustyUi.Empty("\uE895", "Rates will be cleared",
            "Apply the new reporting currency to enter its rates. Line currencies stay the same.");
        resetNotice.Visibility = Visibility.Collapsed;
        currency.SelectionChanged += (_, _) =>
        {
            bool changed = currency.SelectedItem?.ToString() != initialCurrency;
            rateCard.Visibility = ShowIf(!changed);
            resetNotice.Visibility = ShowIf(changed);
        };
        var apply = ActionButton("Apply to estimate", async () =>
        {
            string code = currency.SelectedItem.ToString() ?? Currency;
            bool reset = code != Currency;
            if (Occupied) return;
            if (reset && !await ConfirmAsync($"Report in {code}?", "This clears all rates, not individual line or pending price currencies. Review unmarked imported prices again.", "Change currency")) return;
            editing = true;
            ratesPage.IsHitTestVisible = false;
            try
            {
                var rates = fields.Where(p => !string.IsNullOrWhiteSpace(p.Value.Text)).ToDictionary(p => p.Key, p => p.Value.Text.Trim());
                ShowEstimate(await CallAsync(new { op = "settings", revision, currency = code, tax = tax.Text, rates, reset_rates = reset }), resetRates: true);
                GoTo(0);
                if (reset && pending.Count > 0) Notify("Review the pending prices. They retain the previously detected currencies.");
            }
            finally { editing = false; ratesPage.IsHitTestVisible = true; }
        }, true);
        var settings = Card(Stack(Heading("Estimate settings"), RustyUi.Pair(currency, tax, 305),
            RustyUi.Toolbar(apply, ActionButton("Undo edits", () =>
        {
            BuildRates(Doc.GetProperty("items").Deserialize<Price[]>() ?? []);
            return Task.CompletedTask;
        })),
            Note("Changes take effect only after Apply. Tax is rounded per payment after conversion."),
            Note("Annual costs use 365 daily, 52 weekly, 12 monthly or 4 quarterly payments.")));
        settings.VerticalAlignment = VerticalAlignment.Top;
        ratesPage.Children.Add(RustyUi.Pair(settings, Stack(rateCard, resetNotice), 715, .86));
    }

    private async Task Replace(bool open, string[]? paths = null)
    {
        if (Occupied) return;
        if (open && paths == null)
        {
            string? path;
            opening = true;
            try { path = await OpenFileAsync(".json"); }
            finally { opening = false; }
            if (path != null) await OpenInput([path]);
            return;
        }
        if (HasEdits &&
            !await ConfirmAsync("Replace this estimate?", "Unsaved edits and pending prices will be discarded.", "Replace")) return;
        opening = true;
        var pages = PageSurface.Children.OfType<Control>().Where(page => page.IsEnabled).ToArray();
        foreach (var page in pages) page.IsEnabled = false;
        try
        {
            ShowEstimate(await CallAsync(new { op = open ? "open" : "new", revision, paths }), false, true);
            ClearImport();
            GoTo(0);
        }
        finally
        {
            foreach (var page in pages) page.IsEnabled = true;
            opening = false;
        }
    }

    private async Task Save(bool csv)
    {
        if (Occupied) return;
        if (rateDraft?.Invoke() == true) { GoTo(2); Notify("Apply or undo your pending rates before saving."); return; }
        saving = true;
        try { await WriteCopy(csv); }
        finally { saving = false; }
    }

    private async Task WriteCopy(bool csv)
    {
        var folder = await OpenFolderAsync();
        if (folder == null) return;
        var extension = csv ? ".csv" : ".json";
        var name = new TextBox { Header = $"New filename ({extension})", Text = "Estimate", MaxLength = 180 };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = csv ? "Export table" : "Save estimate",
            Content = Stack(name, Note("Existing files are never replaced. Pending prices are not saved.")),
            PrimaryButtonText = "Save", CloseButtonText = "Cancel" };
        if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;
        string filename = name.Text.Trim();
        if (filename.Length == 0 || filename.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
            throw new InvalidDataException("Enter a valid filename.");
        if (!filename.EndsWith(extension, StringComparison.OrdinalIgnoreCase)) filename += extension;
        string path = Path.Combine(folder, filename);
        long saved = revision;
        await CallAsync(new { op = csv ? "csv" : "save", revision, path });
        if (!csv && saved == revision) ShowEstimate(estimate, false);
        Notify($"Created {filename}.", InfoBarSeverity.Success);
    }

    private static void CopyText(string text)
    {
        var data = new DataPackage();
        data.SetText(text);
        if (!Clipboard.SetContentWithOptions(data, new ClipboardContentOptions { IsAllowedInHistory = false, IsRoamable = false }))
            throw new InvalidOperationException("Could not write to the clipboard.");
    }

    private async Task CopyTable()
    {
        CopyText((await CallAsync(new { op = "table", revision })).ToString());
        Notify("Copied the included lines, sources and totals.");
    }

    private async Task BuildConverter(StackPanel page)
    {
        var groups = (await CallAsync(new { op = "units" })).EnumerateArray().ToArray();
        var family = Choice("Measure", groups.Select(g => g.GetProperty("name").ToString()).ToArray(), 0);
        var unit = new ComboBox { Header = "From", HorizontalAlignment = HorizontalAlignment.Stretch };
        var input = new TextBox { Header = "Value", PlaceholderText = "Enter a number" };
        var results = Stack();
        var empty = RustyUi.Empty("\uE8AB", "Compare units", "Enter a value and press Enter to see all equivalent units.");
        void Reset()
        {
            results.Children.Clear();
            results.Children.Add(empty);
        }
        void SetUnits()
        {
            unit.ItemsSource = groups[family.SelectedIndex].GetProperty("units").EnumerateArray().Select(u => u.ToString()).ToArray();
            unit.SelectedIndex = 0;
            Reset();
        }
        SetUnits();
        family.SelectionChanged += (_, _) => SetUnits();
        input.TextChanged += (_, _) => Reset();
        unit.SelectionChanged += (_, _) => Reset();
        async Task ConvertValue()
        {
            var request = new { op = "convert", family = family.SelectedIndex, from = unit.SelectedIndex, value = input.Text };
            var entries = await CallAsync(request);
            if (request.family != family.SelectedIndex || request.from != unit.SelectedIndex || request.value != input.Text) return;
            results.Children.Clear();
            Grid ConversionRow(FrameworkElement name, FrameworkElement number, FrameworkElement action) =>
                Row(new Grid(), RustyUi.Cells((name, 1), (number, 1.8)), action);
            results.Children.Add(ConversionRow(RustyUi.Cell("Unit", muted: true), RustyUi.Cell("Equivalent", true, true),
                new Grid { Width = 34 }));
            foreach (var entry in entries.EnumerateArray())
            {
                string value = entry.GetProperty("value").ToString();
                string name = entry.GetProperty("unit").ToString();
                var number = RustyUi.Cell(value, numeric: true);
                number.IsTextSelectionEnabled = true;
                number.TextWrapping = TextWrapping.Wrap;
                var copy = IconButton("\uE8C8", $"Copy value in {name}");
                copy.Click += async (_, _) => await GuardAsync(() =>
                {
                    CopyText(value);
                    Notify("Value copied.");
                    return Task.CompletedTask;
                });
                results.Children.Add(ConversionRow(RustyUi.Cell(name), number, copy));
            }
        }
        input.KeyDown += async (_, args) =>
        {
            if (args.Key != VirtualKey.Enter) return;
            args.Handled = true;
            await GuardAsync(ConvertValue);
        };
        var convert = ActionButton("Convert", ConvertValue, true);
        var form = Card(Stack(family, RustyUi.Pair(input, unit, 310), convert, Note("Conversions never change the estimate.")));
        form.VerticalAlignment = VerticalAlignment.Top;
        page.Children.Add(RustyUi.Pair(form, Card(results), 695, .86));
    }
}
