# NSIS standard controls do not guarantee UI Automation patterns. Address
# their real dialog handles, never the foreground desktop or keyboard.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class Wizard {
    const uint WM_GETTEXT = 0x000D, BM_GETCHECK = 0x00F0, BM_CLICK = 0x00F5;
    const uint SMTO_ABORTIFHUNG = 2;

    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint owner);
    [DllImport("user32.dll")]
    public static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    static extern IntPtr FindWindowExW(IntPtr dialog, IntPtr after, string name, string title);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")]
    public static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, UIntPtr capacity,
        [Out] StringBuilder buffer, uint flags, uint timeout, out UIntPtr result);

    public static bool Owned(IntPtr hwnd, int pid) {
        uint owner;
        return hwnd != IntPtr.Zero && GetWindowThreadProcessId(hwnd, out owner) != 0
            && owner == (uint)pid;
    }

    public static IntPtr PageControl(IntPtr dialog, int id, int pid) {
        IntPtr page = FindWindowExW(dialog, IntPtr.Zero, "#32770", null);
        if (!Owned(page, pid)) return IntPtr.Zero;
        IntPtr item = GetDlgItem(page, id);
        return Owned(item, pid) && IsWindowVisible(item) ? item : IntPtr.Zero;
    }

    static ulong Message(IntPtr hwnd, int pid, uint code, StringBuilder text) {
        if (!Owned(hwnd, pid) || !IsWindowVisible(hwnd))
            throw new InvalidOperationException("Lost the installer control");
        if (code == BM_CLICK && !IsWindowEnabled(hwnd))
            throw new InvalidOperationException("Disabled installer control");
        UIntPtr result;
        UIntPtr capacity = text == null ? UIntPtr.Zero : new UIntPtr((uint)text.Capacity);
        if (SendMessageTimeoutW(hwnd, code, capacity, text, SMTO_ABORTIFHUNG, 3000, out result) == IntPtr.Zero)
            throw new InvalidOperationException("Installer control failed to respond");
        return result.ToUInt64();
    }

    public static string Text(IntPtr hwnd, int pid) {
        StringBuilder text = new StringBuilder(8192);
        Message(hwnd, pid, WM_GETTEXT, text);
        return text.ToString();
    }

    public static ulong Check(IntPtr hwnd, int pid) {
        return Message(hwnd, pid, BM_GETCHECK, null);
    }

    public static void Click(IntPtr hwnd, int pid) {
        Message(hwnd, pid, BM_CLICK, null);
    }
}
'@

function Control([int]$id) {
    $handle = [Wizard]::PageControl($dialog, $id, $process.Id)
    if ($handle -ne [IntPtr]::Zero) { return $handle }
}

function Click($button) {
    if ($process.HasExited) { throw 'Installer exited before click' }
    [Wizard]::Click($button, $process.Id)
}

function Advance($button) {
    $label = [Wizard]::Text($button, $process.Id).Replace('&','')
    $ja = [string][char]0x6b21 + [char]0x3078
    if (!($label.StartsWith('Next') -or $label.StartsWith($ja))) { throw 'Unexpected welcome or license button' }
    Click $button
}

$dialog = Wait-For {
    $process.Refresh()
    $w = $process.MainWindowHandle
    if ([Wizard]::Owned($w, $process.Id) -and [Wizard]::IsWindowVisible($w)) {
        $nextButton = [Wizard]::GetDlgItem($w, 1)
        $back = [Wizard]::GetDlgItem($w, 3)
        if ([Wizard]::Owned($nextButton, $process.Id) -and [Wizard]::IsWindowVisible($nextButton) -and
            [Wizard]::IsWindowEnabled($nextButton) -and [Wizard]::Owned($back, $process.Id) -and
            (![Wizard]::IsWindowVisible($back) -or ![Wizard]::IsWindowEnabled($back)) -and
            [Wizard]::Text($w, $process.Id).Contains('Scrinium Bib')) { $w }
    }
} 60
$advance = [Wizard]::GetDlgItem($dialog, 1)
Advance $advance
$agreement = Wait-For { Control 1034 } 60
$license = Wait-For { Control 1000 } 60
$display = [Wizard]::Text($license, $process.Id)
$expected = [IO.File]::ReadAllText((Resolve-Path -LiteralPath 'LICENSE').Path)
if (($display.Trim() -replace '\s+',' ') -cne ($expected.Trim() -replace '\s+',' ')) { throw 'Incorrect MIT license' }
if ([Wizard]::Check($agreement, $process.Id) -ne 0 -or [Wizard]::IsWindowEnabled($advance)) {
    throw 'Expected unchecked mandatory agreement'
}
Click $agreement
$accepted = Wait-For {
    [Wizard]::Check($agreement, $process.Id) -eq 1 -and [Wizard]::IsWindowEnabled($advance)
} 60
Advance $advance
$edit = Wait-For { Control 1019 } 60
$directory = [Wizard]::Text($edit, $process.Id)
@{ directory = $directory; text = $display } | ConvertTo-Json -Compress
