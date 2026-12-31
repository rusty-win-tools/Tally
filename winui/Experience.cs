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
        Header = "Paste prices or read an image locally", AcceptsReturn = true, Height = 140,
        TextWrapping = TextWrapping.Wrap, PlaceholderText = "One price per line, for example Internet $65 / month"
    };
    private readonly ListView review = new() { MaxHeight = 340, SelectionMode = ListViewSelectionMode.Multiple };
    private readonly TextBlock reviewStatus = new() { TextWrapping = TextWrapping.Wrap };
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

    private static StackPanel Bar(params UIElement[] elements)
    {
        var panel = Stack(elements);
        panel.Orientation = Orientation.Horizontal;
        return panel;
    }

    private static Grid Columns(params FrameworkElement[] elements)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        foreach (var item in elements)
        {
            Grid.SetColumn(item, grid.ColumnDefinitions.Count);
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            grid.Children.Add(item);
        }
        return grid;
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
            Bar(ActionButton("New", () => Replace(false)), ActionButton("Open", () => Replace(true)),
                ActionButton("Save as", () => Save(false)), ActionButton("+ Line", () => EditPrice(-1), true)));
        AddPage("Add prices", "\uE8B5", ImportPage(), EnsureEstimate,
            Bar(ActionButton("Capture region  ·  F8", CaptureRegion), ActionButton("Open image", ChooseImage)));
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
            Border Metric(string title, string key) => Card(Stack(Caption(title),
                new TextBlock { Text = $"{Currency} {totals.GetProperty(key)}", FontSize = 21,
                    TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true }));
            estimatePage.Children.Add(Columns(Metric("Monthly equivalent", "monthly"),
                Metric("Annual recurring", "recurring"), Metric("First year", "year")));
            estimatePage.Children.Add(Caption($"{totals.GetProperty("rows")} included   •   One-time: {totals.GetProperty("once")}   •   First-year tax: {totals.GetProperty("tax")}   •   Monthly excludes one-time costs"));
        }
        else
        {
            estimatePage.Children.Add(new InfoBar { Title = "Totals paused", Message = state.GetProperty("problem").ToString(),
                IsClosable = false, IsOpen = true, Severity = InfoBarSeverity.Warning });
        }
        estimatePage.Children.Add(Bar(Link("Add prices", 1), ActionButton("Capture", CaptureRegion),
            Link($"Rates  ·  {Doc.GetProperty("tax")}% tax", 2), ActionButton("Copy table", CopyTable),
            ActionButton("Export CSV", () => Save(true))));
        int remaining = estimate.GetProperty("remaining").GetInt32();
        var undo = ActionButton("Undo remove", RestoreLine);
        var removed = estimate.GetProperty("restore");
        undo.Visibility = ShowIf(removed.ValueKind == JsonValueKind.Object);
        undo.IsEnabled = remaining > 0;
        if (removed.ValueKind == JsonValueKind.Object) ToolTipService.SetToolTip(undo, $"Restore {removed.GetProperty("name")}");
        estimatePage.Children.Add(Row(new Grid(), Heading($"Line items  ·  {lines.Length}" + (dirty ? "   •   Unsaved" : "")), undo));
        if (lines.Length == 0)
            estimatePage.Children.Add(Card(Stack(Heading("Start a cost comparison"),
                Caption("Use + Line for a single payment, subscription or credit. Import several with Add prices."))));
        else estimatePage.Children.Add(EstimateLines(lines));
        if (remaining == 0) estimatePage.Children.Add(Caption("This estimate has 1,000 lines. Remove a line to make room."));
        estimatePage.Children.Add(Caption("Drop one JSON estimate or price image.  Ctrl+O Open   ·   Ctrl+N Line   ·   Ctrl+S Save as   ·   Ctrl+Shift+S Export CSV"));
        estimatePage.Children.Add(Caption("Save as creates a new JSON file. Included source text also appears in copied and exported tables."));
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
        var panel = Stack(name, Columns(amount, currency), Columns(quantity, period), Bar(taxable, included), error);
        if (original.source.Length > 0)
            panel.Children.Add(new TextBlock { Text = $"Source: {original.source}", TextWrapping = TextWrapping.Wrap });
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = index < 0 ? "New line" : "Edit line",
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
        review.SelectionChanged += (_, _) => UpdateSelection();
        UpdateSelection();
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
        return new ScrollViewer { Content = Stack(Card(Stack(
            Caption("Drop an image or use Ctrl+I. Check the text, then press Ctrl+Enter to find prices."), CaptureShortcut(), sourcePreview,
            sourceText, Bar(find, unlock, discard))), reviewStatus, Bar(ActionButton("Select all", () =>
        {
            review.SelectAll();
            return Task.CompletedTask;
        }), ActionButton("Clear selection", () => { review.SelectedItems.Clear(); return Task.CompletedTask; }),
            ActionButton("Review selected", ReviewPrices, true)), review,
            Caption("Only selected lines and their source text enter the estimate. Other pending text is not saved.")) };
    }

    private int[] SelectedPrices() => review.SelectedItems.Cast<StackPanel>().Select(p => (int)p.Tag).Order().ToArray();

    private void UpdateSelection()
    {
        sourceText.IsReadOnly = pending.Count > 0;
        int room = estimate.ValueKind == JsonValueKind.Object ? estimate.GetProperty("remaining").GetInt32() : 0;
        reviewStatus.Text = pending.Count == 0
            ? "No clipboard monitoring. Correct prices, IDs, dates and billing periods before adding."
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
            content.Children.Add(Caption("Adding finishes this import and clears unselected suggestions."));
            var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = $"Add {items.Length} prices?",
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
            var row = Bar(ActionButton($"Edit {i + 1}", () => EditPrice(index, true)),
                Stack(Heading($"{item.name}  ·  {Describe(item)}"), Caption(item.source)));
            ToolTipService.SetToolTip(row, item.source);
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
        var ratePanel = Stack(Heading($"One foreign unit in {Currency}"), Caption("Enter positive rates with up to six decimals. No live feed."));
        foreach (var code in Currencies.Where(c => c != Currency))
        {
            var inUse = lines.Any(l => l.included && l.currency == code);
            var box = new TextBox { MaxLength = 88, PlaceholderText = inUse ? "Required" : "Optional",
                Text = Doc.GetProperty("rates").TryGetProperty(code, out var value) ? value.ToString() : "" };
            AutomationProperties.SetName(box, $"One {code} in {Currency}");
            fields[code] = box;
            ratePanel.Children.Add(Columns(Heading($"1 {code}"), box, Caption(inUse ? $"{Currency}   •   In use" : Currency)));
        }
        rateDraft = () => tax.Text != saved.GetProperty("tax").ToString() ||
            currency.SelectedItem?.ToString() != initialCurrency ||
            fields.Any(f => f.Value.Text != (saved.GetProperty("rates").TryGetProperty(f.Key, out var v) ? v.ToString() : ""));
        currency.SelectionChanged += (_, _) => ratePanel.Visibility = currency.SelectedItem?.ToString() == initialCurrency
            ? Visibility.Visible : Visibility.Collapsed;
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
        ratesPage.Children.Add(Card(Stack(Columns(currency, tax), Bar(apply, ActionButton("Undo edits", () =>
        {
            BuildRates(Doc.GetProperty("items").Deserialize<Price[]>() ?? []);
            return Task.CompletedTask;
        })),
            Caption("Changes take effect only after Apply. Tax is rounded per payment after conversion."),
            Caption("Annual costs use 365 daily, 52 weekly, 12 monthly or 4 quarterly payments."))));
        ratesPage.Children.Add(Card(ratePanel));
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
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = csv ? "Export table" : "Save estimate",
            Content = Stack(name, Caption("Existing files are never replaced. Pending prices are not saved.")),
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
        void SetUnits()
        {
            unit.ItemsSource = groups[family.SelectedIndex].GetProperty("units").EnumerateArray().Select(u => u.ToString()).ToArray();
            unit.SelectedIndex = 0;
            results.Children.Clear();
        }
        SetUnits();
        family.SelectionChanged += (_, _) => SetUnits();
        input.TextChanged += (_, _) => results.Children.Clear();
        unit.SelectionChanged += (_, _) => results.Children.Clear();
        async Task ConvertValue()
        {
            var request = new { op = "convert", family = family.SelectedIndex, from = unit.SelectedIndex, value = input.Text };
            var entries = await CallAsync(request);
            if (request.family != family.SelectedIndex || request.from != unit.SelectedIndex || request.value != input.Text) return;
            results.Children.Clear();
            foreach (var entry in entries.EnumerateArray())
            {
                string value = entry.GetProperty("value").ToString();
                results.Children.Add(Card(Columns(Heading(entry.GetProperty("unit").ToString()),
                    new TextBlock { Text = value, IsTextSelectionEnabled = true, VerticalAlignment = VerticalAlignment.Center },
                    ActionButton("Copy value", () => { CopyText(value); Notify("Value copied."); return Task.CompletedTask; }))));
            }
        }
        input.KeyDown += async (_, args) =>
        {
            if (args.Key != VirtualKey.Enter) return;
            args.Handled = true;
            await GuardAsync(ConvertValue);
        };
        var convert = ActionButton("Convert", ConvertValue, true);
        page.Children.Add(Card(Stack(Columns(family, input, unit), convert, Caption("Unit conversions never change the estimate."))));
        page.Children.Add(results);
    }
}
