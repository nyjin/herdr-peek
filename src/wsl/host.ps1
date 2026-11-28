# peek's Windows host: one long-lived powershell.exe that peek in WSL starts (src/wsl/host.rs) and asks for the
# Windows clipboard and settings. It reads one request per line on stdin and writes exactly one reply line on stdout:
#
#   SEQ              -> OK <the clipboard's sequence number>
#   GET              -> OK <the clipboard's text, UTF-8 in base64>   (just "OK" when it holds no text)
#   SET <base64>     -> OK                                           (puts the UTF-8 text on the clipboard)
#   SETPNG <path>    -> OK                                           (puts the PNG at a Windows path as an image)
#   DARK             -> OK 1 | OK 0                                  (apps use the dark theme)
#   DBLCLICK         -> OK <the double-click interval in ms>
#
# Anything that fails answers ERR <the error message, UTF-8 in base64>. Nothing else may reach stdout: a stray line
# would shift every later reply by one, so every value not sent as a reply is discarded ($null = ...).
#
# By hand: powershell.exe -NoProfile -STA -File host.ps1, then type SEQ and press Enter.

$ErrorActionPreference = 'Stop'
$utf8 = New-Object System.Text.UTF8Encoding $false
# SETPNG's path arrives as UTF-8 (a Korean folder name, say); the replies are ASCII. Either setter may throw where
# the process has no console (the watcher runs detached), which must not end the host.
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
            $image = [System.Drawing.Image]::FromFile($arg)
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
