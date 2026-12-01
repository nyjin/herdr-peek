# peek's Windows host: one long-lived powershell.exe that peek in WSL starts (src/wsl/host.rs) and asks for the
# Windows clipboard and settings. It reads one request per line on stdin and writes exactly one reply line on stdout:
#
#   SEQ              -> OK <the clipboard's sequence number>
#   LOOK             -> OK <sequence number> <text>       (both at one moment; just "OK <number>" with no text;
#                       "OK <number> !<format>" when the copy is marked "do not record", its text left unread)
#   GET              -> OK <text>                         (just "OK" when the clipboard holds no text; for use by hand)
#   SET <text>       -> OK                                (puts the text on the clipboard)
#   SETPNG <path>    -> OK                                (puts the PNG at that Windows path on it as an image)
#   DARK             -> OK 1 | OK 0                       (apps use the dark theme)
#   DBLCLICK         -> OK <the double-click interval in ms>
#
# Text and paths are UTF-8 in base64, so every line is ASCII and no console code page can garble one. Anything that
# fails answers ERR <the error message, UTF-8 in base64>. Nothing else should reach stdout: every value not sent as
# a reply is discarded ($null = ...), and the warning, progress and information streams are silenced. (peek skips a
# line that is not a reply, so one that slips out cannot shift the replies after it.)
#
# By hand, from WSL (a file needs -ExecutionPolicy Bypass on a default Windows; peek itself passes the script as
# -EncodedCommand, which the policy does not cover):
#   powershell.exe -NoProfile -STA -ExecutionPolicy Bypass -File "$(wslpath -w ~/herdr-peek/src/wsl/host.ps1)"
# then type SEQ and press Enter.

$ErrorActionPreference = 'Stop'
$WarningPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'
$InformationPreference = 'SilentlyContinue'
$utf8 = New-Object System.Text.UTF8Encoding $false
# Every line is ASCII, so the console's encodings only matter for safety. Either setter may throw where the process
# has no console (the watcher runs detached), which must not end the host.
try { [Console]::InputEncoding = $utf8 } catch { }
try { [Console]::OutputEncoding = $utf8 } catch { }

$null = Add-Type -AssemblyName System.Windows.Forms
$null = Add-Type -AssemblyName System.Drawing
$null = Add-Type -Namespace Peek -Name User32 -MemberDefinition @'
[DllImport("user32.dll")]
public static extern uint GetClipboardSequenceNumber();
'@

function ConvertTo-Base64([string] $text) {
    [Convert]::ToBase64String($utf8.GetBytes($text))
}

function ConvertFrom-Base64([string] $b64) {
    $utf8.GetString([Convert]::FromBase64String($b64))
}

function Invoke-Request([string] $verb, [string] $arg) {
    switch ($verb) {
        'SEQ' {
            return [Peek.User32]::GetClipboardSequenceNumber()
        }
        'LOOK' {
            # The number before and after the read must agree, or another program copied in between: read again.
            # A copy marked for clipboard watchers to leave alone (password managers mark theirs so) is answered by
            # its format, checked by name before the text is read, and its text is not read at all.
            for ($try = 0; $try -lt 3; $try++) {
                $before = [Peek.User32]::GetClipboardSequenceNumber()
                if ([System.Windows.Forms.Clipboard]::ContainsData('ExcludeClipboardContentFromMonitorProcessing')) {
                    return "$before !ExcludeClipboardContentFromMonitorProcessing"
                }
                $text = Get-Clipboard -Raw
                $after = [Peek.User32]::GetClipboardSequenceNumber()
                if ($before -eq $after) { break }
            }
            # a copy landed during every read: the text read is one whose marker was not checked
            if ($before -ne $after) { return "$after" }
            if ($null -eq $text) { return "$after" }
            return "$after " + (ConvertTo-Base64 $text)
        }
        'GET' {
            $text = Get-Clipboard -Raw
            if ($null -eq $text) { return '' }
            return ConvertTo-Base64 $text
        }
        'SET' {
            $text = ConvertFrom-Base64 $arg
            # Set-Clipboard refuses an empty string
            if ($text -eq '') { [System.Windows.Forms.Clipboard]::Clear() } else { Set-Clipboard -Value $text }
            return ''
        }
        'SETPNG' {
            $image = [System.Drawing.Image]::FromFile((ConvertFrom-Base64 $arg))
            try { [System.Windows.Forms.Clipboard]::SetImage($image) } finally { $image.Dispose() }
            return ''
        }
        'DARK' {
            $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
            $light = Get-ItemPropertyValue -Path $key -Name AppsUseLightTheme
            if ($light -eq 0) { return '1' } else { return '0' }
        }
        'DBLCLICK' {
            return [System.Windows.Forms.SystemInformation]::DoubleClickTime
        }
        default {
            throw "unknown request: $verb"
        }
    }
}

while ($null -ne ($line = [Console]::In.ReadLine())) {
    $verb, $arg = $line -split ' ', 2
    try {
        $value = [string] (Invoke-Request $verb $arg)
        $reply = if ($value -eq '') { 'OK' } else { "OK $value" }
    } catch {
        $reply = 'ERR ' + (ConvertTo-Base64 $_.Exception.Message)
    }
    [Console]::Out.WriteLine($reply)
    [Console]::Out.Flush()
}
