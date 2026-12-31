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

    private Border EstimateLines(Price[] lines)
    {
        var query = lineFilter = new TextBox { Text = lineQuery, PlaceholderText = "Find item, amount, currency or source  ·  Ctrl+F" };
        AutomationProperties.SetName(query, "Filter estimate lines without changing totals");
        var list = new ListView { MaxHeight = 360, SelectionMode = ListViewSelectionMode.None };
        AutomationProperties.SetName(list, "Estimate lines");
        var count = Caption("");
        var previous = new Button { Content = "Previous" };
        var next = new Button { Content = "Next" };
        var pager = Bar(previous, next, count);
        previous.Click += (_, _) => { linePage--; Refresh(); };
        next.Click += (_, _) => { linePage++; Refresh(); };

        void Add(int index)
        {
            var item = lines[index];
            string name = string.IsNullOrWhiteSpace(item.name) ? "Untitled" : item.name;
            var included = new CheckBox { IsChecked = item.included, MinWidth = 30 };
            var tax = new CheckBox { Content = "Tax", IsChecked = item.taxable, MinWidth = 55 };
            AutomationProperties.SetName(included, $"Include line {index + 1}: {name}");
            AutomationProperties.SetName(tax, $"Apply tax to line {index + 1}: {name}");
            var edit = ActionButton("Edit", () => EditPrice(index));
            AutomationProperties.SetName(edit, $"Edit or remove line {index + 1}: {name}");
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
            var nameLabel = Heading($"{index + 1}.   {name}");
            nameLabel.TextTrimming = TextTrimming.CharacterEllipsis;
            var details = Stack(nameLabel, Caption(Describe(item)));
            details.Spacing = 2;
            details.Opacity = item.included ? 1 : .7;
            ToolTipService.SetToolTip(details, item.source.Length > 0 ? $"{name}\n{item.source}" : name);
            var row = Row(included, details, Bar(tax, edit));
            row.Margin = new Thickness(0, 5, 0, 5);
            list.Items.Add(new ListViewItem { Content = row, HorizontalContentAlignment = HorizontalAlignment.Stretch });
        }

        void Refresh()
        {
            string term = lineQuery.Trim();
            var matches = Enumerable.Range(0, lines.Length).Where(i => term.Length == 0 ||
                lines[i].name.Contains(term, StringComparison.CurrentCultureIgnoreCase) ||
                lines[i].source.Contains(term, StringComparison.CurrentCultureIgnoreCase) ||
                Describe(lines[i]).Contains(term, StringComparison.CurrentCultureIgnoreCase)).ToArray();
            linePage = Math.Clamp(linePage, 0, Math.Max(0, (matches.Length - 1) / LinePageSize));
            int offset = linePage * LinePageSize, end = Math.Min(matches.Length, offset + LinePageSize);
            previous.IsEnabled = offset > 0;
            next.IsEnabled = end < matches.Length;
            previous.Visibility = next.Visibility = ShowIf(matches.Length > LinePageSize);
            count.Text = matches.Length == 0 ? "No matches. Try another term." :
                $"{offset + 1}–{end} of {matches.Length}   ·   Totals use all included lines.";
            list.Items.Clear();
            for (int i = offset; i < end; i++) Add(matches[i]);
        }

        query.TextChanged += (_, _) =>
        {
            if (lineFilter != query || lineQuery == query.Text) return;
            lineQuery = query.Text;
            linePage = 0;
            Refresh();
        };
        Refresh();
        return Card(Stack(query, pager, Caption("Check a line to include it. Edit to change its details or remove it."), list));
    }
}
