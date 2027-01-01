using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private const int LinePageSize = 25;
    private TextBox? lineFilter;
    private string lineQuery = "";
    private int linePage;

    private async Task FindLine()
    {
        await EnsureEstimate();
        GoTo(0);
        if (lineFilter == null) { Notify("Add a line first."); return; }
        lineFilter.Focus(FocusState.Keyboard);
        lineFilter.SelectAll();
        lineFilter.StartBringIntoView();
    }

    private async Task RestoreLine()
    {
        if (Occupied) return;
        editing = true;
        try
        {
            int index = estimate.GetProperty("restore").GetProperty("index").GetInt32();
            var next = await CallAsync(new { op = "undo_remove", revision });
            lineQuery = "";
            linePage = index / LinePageSize;
            ShowEstimate(next);
        }
        finally { editing = false; }
    }

    private Border EstimateLines(Price[] lines, Panel title)
    {
        var query = lineFilter = new TextBox { Text = lineQuery, PlaceholderText = "Find an item, amount or source  ·  Ctrl+F" };
        AutomationProperties.SetName(query, "Filter estimate lines without changing totals");
        var list = new ListView { MaxHeight = 520, SelectionMode = ListViewSelectionMode.None };
        AutomationProperties.SetName(list, "Estimate lines");
        var count = Caption("");
        var previous = IconButton("\uE76B", "Previous group of lines");
        var next = IconButton("\uE76C", "Next group of lines");
        var pager = RustyUi.Toolbar(count, previous, next);
        var empty = RustyUi.Empty("\uE721", "No matching lines", "Try another item, currency or amount, or clear the filter.");
        Grid Fields(string item, string cadence, string quantity, string price, bool header = false) =>
            RustyUi.Cells((RustyUi.Cell(item, muted: header), 2.6), (RustyUi.Cell(cadence, muted: true), 1.2),
                (RustyUi.Cell(quantity, true, header), .8), (RustyUi.Cell(price, true, header), 1.8));
        var includeTitle = RustyUi.Cell("Use", muted: true);
        includeTitle.Width = 34;
        var flags = RustyUi.Cells((RustyUi.Cell("Tax", muted: true), 1), (RustyUi.Cell("Edit", muted: true), 1));
        flags.Width = 76;
        var header = Row(includeTitle, Fields("Item", "Billing", "Qty", "Unit price", true), flags);
        var strip = RustyUi.Inset(header);
        strip.Padding = new Thickness(8, 6, 8, 6);
        list.Header = strip;
        var periods = estimate.GetProperty("periods").EnumerateArray()
            .ToDictionary(p => p.GetProperty("id").ToString(), p => p.GetProperty("label").ToString());

        void Add(int index)
        {
            var item = lines[index];
            string name = string.IsNullOrWhiteSpace(item.name) ? "Untitled" : item.name;
            var included = new CheckBox { IsChecked = item.included, MinWidth = 0, Width = 34 };
            var tax = new CheckBox { IsChecked = item.taxable, MinWidth = 0, Width = 34 };
            AutomationProperties.SetName(included, $"Include line {index + 1}: {name}");
            AutomationProperties.SetName(tax, $"Apply tax to line {index + 1}: {name}");
            var edit = IconButton("\uE70F", $"Edit or remove line {index + 1}: {name}");
            edit.Click += async (_, _) => await GuardAsync(() => EditPrice(index));
            async void Mark(object sender, RoutedEventArgs args)
            {
                if (!Occupied)
                {
                    editing = true;
                    try
                    {
                        await GuardAsync(async () => ShowEstimate(await CallAsync(new
                        {
                            op = "mark", revision, index, included = included.IsChecked == true, taxable = tax.IsChecked == true
                        })));
                    }
                    finally { editing = false; }
                }
                if (query != lineFilter) return;
                tax.IsChecked = item.taxable;
                included.IsChecked = item.included;
            }
            included.Click += Mark;
            tax.Click += Mark;
            var details = Fields($"{index + 1}. {name}", periods[item.period], item.quantity.ToString(),
                $"{item.currency} {item.price}");
            details.Opacity = item.included ? 1 : .72;
            string label = $"{name}  ·  {Describe(item)}";
            ToolTipService.SetToolTip(details, item.source.Length > 0 ? $"{label}\n{item.source}" : label);
            var row = Row(included, details, RustyUi.Toolbar(tax, edit));
            var entry = new ListViewItem { Style = StyleFor("ResultItem"), Content = row,
                Padding = new Thickness(8, 3, 8, 3), Margin = new Thickness(0) };
            AutomationProperties.SetName(entry, label);
            list.Items.Add(entry);
        }

        void Refresh()
        {
            string term = lineQuery.Trim();
            var matches = Enumerable.Range(0, lines.Length).Where(i => term.Length == 0 ||
                lines[i].name.Contains(term, StringComparison.CurrentCultureIgnoreCase) ||
                lines[i].source.Contains(term, StringComparison.CurrentCultureIgnoreCase) ||
                periods[lines[i].period].Contains(term, StringComparison.CurrentCultureIgnoreCase) ||
                Describe(lines[i]).Contains(term, StringComparison.CurrentCultureIgnoreCase)).ToArray();
            linePage = Math.Clamp(linePage, 0, Math.Max(0, (matches.Length - 1) / LinePageSize));
            int offset = linePage * LinePageSize, end = Math.Min(matches.Length, offset + LinePageSize);
            previous.IsEnabled = offset > 0;
            next.IsEnabled = end < matches.Length;
            previous.Visibility = next.Visibility = ShowIf(matches.Length > LinePageSize);
            count.Text = matches.Length == 0 ? "" : $"{offset + 1}–{end} of {matches.Length}";
            empty.Visibility = ShowIf(matches.Length == 0);
            list.Visibility = ShowIf(matches.Length > 0);
            list.Items.Clear();
            for (int i = offset; i < end; i++) Add(matches[i]);
        }

        previous.Click += (_, _) => { linePage--; Refresh(); };
        next.Click += (_, _) => { linePage++; Refresh(); };
        query.TextChanged += (_, _) =>
        {
            if (lineFilter != query || lineQuery == query.Text) return;
            lineQuery = query.Text;
            linePage = 0;
            Refresh();
        };
        Refresh();
        return Card(Stack(RustyUi.Pair(title, query, 685, 1.2), list, empty,
            Row(new Grid(), Note("Check Use to include a line. Filtering does not change totals."), pager)));
    }
}
