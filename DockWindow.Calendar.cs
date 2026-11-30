using System.Globalization;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Pudding;

public partial class DockWindow
{
    private static readonly ChineseLunisolarCalendar LunarCalendar = new();
    private const string ChineseDigits = "〇一二三四五六七八九十";
    private static readonly string[] LunarMonths = ["正", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "腊"];
    private DateTime? _calendarToday;
    private DateTime _calendarMonth;
    private MenuBackdrop? _calendarBackdrop;

    private void ToggleCalendar(object sender, RoutedEventArgs e)
    {
        if (CalendarPopup.IsOpen && _calendarBackdrop?.IsClosing != true)
        {
            CloseCalendar();
            return;
        }

        CloseQuickControls();
        CloseNotifications();
        CloseOpenMenu();
        ShowCurrentMonth(sender, e);
        if (CalendarPopup.IsOpen)
        {
            CalendarOpened(this, EventArgs.Empty);
            return;
        }
        CalendarPopup.IsOpen = true;
    }

    private void CloseCalendar(bool immediate = false)
    {
        if (!CalendarPopup.IsOpen)
            return;
        if (immediate || _closing || _calendarBackdrop is null)
        {
            CalendarPopup.IsOpen = false;
            return;
        }
        _calendarBackdrop.BeginClose(() => CalendarPopup.IsOpen = false);
    }

    private void CalendarOpened(object? sender, EventArgs e)
    {
        SystemClock.SetResourceReference(Control.BackgroundProperty, "DockControlSelection");
        CalendarSurface.Background = _statusPopupBrush;
        _calendarBackdrop ??= new MenuBackdrop(_statusPopupBrush);
        _calendarBackdrop.Open(CalendarSurface);
        HideCaption(immediate: true);
        Dispatcher.InvokeAsync(() => { if (CalendarPopup.IsOpen) Keyboard.Focus(CalendarPrevious); }, DispatcherPriority.Input);
    }

    private void CalendarClosed(object? sender, EventArgs e)
    {
        _calendarBackdrop?.Close();
        SystemClock.ClearValue(Control.BackgroundProperty);
    }

    private void DismissCalendar(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Escape)
            return;
        CloseCalendar();
        SystemClock.Focus();
        e.Handled = true;
    }

    private void PreviousCalendarMonth(object sender, RoutedEventArgs e) => DisplayCalendar(_calendarMonth.AddMonths(-1));
    private void NextCalendarMonth(object sender, RoutedEventArgs e) => DisplayCalendar(_calendarMonth.AddMonths(1));
    private void ShowCurrentMonth(object sender, RoutedEventArgs e) => DisplayCalendar(_calendarToday ?? DateTime.Today);

    private void OpenNotifications(object sender, RoutedEventArgs e)
    {
        OpenNotificationsPanel();
    }

    private void UpdateCalendarDate(DateTime date)
    {
        if (_calendarToday == date)
            return;

        bool followingCurrentMonth = _calendarToday is { } previous &&
            _calendarMonth.Year == previous.Year && _calendarMonth.Month == previous.Month;
        _calendarToday = date;
        string monthDay = date.ToString("M'月'd'日'", CultureInfo.InvariantCulture);
        string weekday = CultureInfo.GetCultureInfo("zh-CN").DateTimeFormat.GetDayName(date.DayOfWeek);
        ClockDate.Text = $"{monthDay} 周{weekday[^1]}";
        CalendarToday.Text = $"{monthDay}，{weekday}";
        string? lunar = FormatLunarDate(date);
        CalendarLunarDate.Text = lunar;
        CalendarLunarDate.Visibility = lunar is null ? Visibility.Collapsed : Visibility.Visible;
        AutomationProperties.SetName(SystemClock, $"{CalendarToday.Text}，日历和通知");

        if (CalendarPopup.IsOpen)
            DisplayCalendar(followingCurrentMonth ? date : _calendarMonth);
    }

    private static string? FormatLunarDate(DateTime date)
    {
        if (date < LunarCalendar.MinSupportedDateTime || date > LunarCalendar.MaxSupportedDateTime)
            return null;

        int month = LunarCalendar.GetMonth(date);
        int day = LunarCalendar.GetDayOfMonth(date);
        int leapMonth = LunarCalendar.GetLeapMonth(LunarCalendar.GetYear(date));
        string prefix = month == leapMonth ? "闰" : "";
        if (leapMonth > 0 && month >= leapMonth)
            month--;

        string dayText = day switch
        {
            <= 10 => $"初{ChineseDigits[day]}",
            < 20 => $"十{ChineseDigits[day - 10]}",
            20 => "二十",
            < 30 => $"廿{ChineseDigits[day - 20]}",
            _ => "三十"
        };
        return $"{prefix}{LunarMonths[month - 1]}月{dayText}";
    }

    private void DisplayCalendar(DateTime date)
    {
        var today = _calendarToday ?? DateTime.Today;
        _calendarMonth = new DateTime(date.Year, date.Month, 1);
        CalendarMonth.Text = _calendarMonth.ToString("yyyy 年 M 月", CultureInfo.InvariantCulture);
        CalendarPrevious.IsEnabled = _calendarMonth.Year > 1 || _calendarMonth.Month > 1;
        CalendarNext.IsEnabled = _calendarMonth.Year < 9999 || _calendarMonth.Month < 12;
        CalendarGrid.Children.Clear();
        foreach (string heading in new[] { "一", "二", "三", "四", "五", "六", "日" })
            CalendarGrid.Children.Add(CreateCalendarCell(heading, dimmed: true, current: false));

        int offset = ((int)_calendarMonth.DayOfWeek + 6) % 7;
        int days = DateTime.DaysInMonth(date.Year, date.Month);
        for (int i = 0; i < 42; i++)
        {
            int day = i - offset + 1;
            bool exists = day >= 1 && day <= days;
            CalendarGrid.Children.Add(CreateCalendarCell(exists ? day.ToString(CultureInfo.InvariantCulture) : "",
                dimmed: false, current: exists && today.Year == date.Year && today.Month == date.Month && today.Day == day));
        }
    }

    private Border CreateCalendarCell(string text, bool dimmed, bool current)
    {
        return new Border
        {
            Height = 28,
            Margin = new Thickness(3, 1, 3, 1),
            CornerRadius = new CornerRadius(6),
            Background = current ? (Brush)FindResource("DockControlSelection") : Brushes.Transparent,
            Child = new TextBlock
            {
                Text = text,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
                Foreground = (Brush)FindResource(dimmed ? "MutedBrush" : "TextBrush"),
                FontWeight = current ? FontWeights.SemiBold : FontWeights.Normal,
                FontSize = dimmed ? 11 : 12
            }
        };
    }
}
