using System.Runtime.InteropServices;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Windowing;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private const int HotkeyId = 0x541A;
    private delegate nint WindowProcedure(nint hwnd, uint message, nuint wParam, nint lParam, nuint id, nuint data);
    private WindowProcedure? hotkeyHandler;

    [DllImport("user32.dll")]
    private static extern bool RegisterHotKey(nint hwnd, int id, uint modifiers, uint key);
    [DllImport("user32.dll")]
    private static extern bool UnregisterHotKey(nint hwnd, int id);
    [DllImport("comctl32.dll")]
    private static extern bool SetWindowSubclass(nint hwnd, WindowProcedure procedure, nuint id, nuint data);
    [DllImport("comctl32.dll")]
    private static extern bool RemoveWindowSubclass(nint hwnd, WindowProcedure procedure, nuint id);
    [DllImport("comctl32.dll")]
    private static extern nint DefSubclassProc(nint hwnd, uint message, nuint wParam, nint lParam);

    private ToggleSwitch CaptureShortcut()
    {
        var toggle = new ToggleSwitch
        {
            Header = "Ctrl+Alt+Y from any app while Tally is running", OnContent = "Enabled", OffContent = "Off · F8 here still works"
        };
        toggle.Toggled += (_, _) =>
        {
            if (!toggle.IsOn) { ReleaseShortcut(); return; }
            if (hotkeyHandler != null) return;
            const uint CtrlAltNoRepeat = 0x4003;
            WindowProcedure handler = OnHotkey;
            if (SetWindowSubclass(Hwnd, handler, HotkeyId, 0))
            {
                hotkeyHandler = handler;
                if (RegisterHotKey(Hwnd, HotkeyId, CtrlAltNoRepeat, 'Y')) return;
            }
            toggle.IsOn = false;
            Notify("Ctrl+Alt+Y is unavailable. Use F8 in Tally.", InfoBarSeverity.Warning);
        };
        return toggle;
    }

    private nint OnHotkey(nint hwnd, uint message, nuint wParam, nint lParam, nuint id, nuint data)
    {
        const uint Hotkey = 0x0312;
        if (message != Hotkey || wParam != HotkeyId) return DefSubclassProc(hwnd, message, wParam, lParam);
        Root.DispatcherQueue.TryEnqueue(async () =>
        {
            if (hotkeyHandler == null || Occupied || hostDialog || hostReceivingInputs || hostClosing || hostCheckingClose) return;
            await GuardAsync(async () =>
            {
                if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
                    presenter.Restore();
                Activate();
                await CaptureRegion();
            });
        });
        return 0;
    }

    private void ReleaseShortcut()
    {
        if (hotkeyHandler == null) return;
        UnregisterHotKey(Hwnd, HotkeyId);
        if (RemoveWindowSubclass(Hwnd, hotkeyHandler, HotkeyId)) hotkeyHandler = null;
    }

    partial void OnPreviewClosed() => ReleaseShortcut();
}
