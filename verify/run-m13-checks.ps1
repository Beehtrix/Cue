# M13 live check: ask by voice (hold right Ctrl + right Alt, speak, let go). Run with:
#   powershell -STA -NoProfile -ExecutionPolicy Bypass -File verify\run-m13-checks.ps1
# Needs the embedded debug build:  pnpm exec vite build; cd src-tauri; cargo build --features tauri/custom-protocol
# No microphone, key or network: a wav plays instead of the mic (debug-only CUE_VOICE_FILE) and a local fake model server
# answers. The check presses the two modifier keys with keybd_event (nothing else), so do not type while it runs.
# Uses a throwaway config folder. Progress comes from cue's debug log, which never contains the question or answer text.
param([string]$Exe = "$PSScriptRoot\..\src-tauri\target\debug\cue.exe", [string]$OutDir = "$env:TEMP\cue-m13")
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Exe = (Resolve-Path $Exe).Path
$sidecarDir = (Resolve-Path (Join-Path $PSScriptRoot '..\ml-sidecar')).Path
$py = Join-Path $sidecarDir '.venv\Scripts\python.exe'
$wav = (& $py -c "import os,moonshine_voice as m;print(os.path.join(os.path.dirname(m.__file__),'assets','two_cities.wav'))")
$log = Join-Path $OutDir 'cue.log'
if (Get-Process cue -ErrorAction SilentlyContinue) { throw 'Cue is running. Close it first; this check starts its own copy.' }
$results = @()
function Check($name, $ok, $detail = '') { $script:results += [pscustomobject]@{ Name = $name; Ok = [bool]$ok; Detail = $detail }; Write-Host ("{0,-4} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail) }
function Wait-Log($pattern, $sec = 30) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { $t = Get-Content -Raw $log -ErrorAction SilentlyContinue; if ($t -match $pattern) { return $Matches }; Start-Sleep -Milliseconds 200 }; return $null }
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Keys {
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public static void Down(byte vk) { keybd_event(vk, 0, 0, UIntPtr.Zero); }
  public static void Up(byte vk) { keybd_event(vk, 0, 2, UIntPtr.Zero); }
}
'@
$LCTRL = 0xA2; $LALT = 0xA4; $RCTRL = 0xA3; $RALT = 0xA5
function Hold($ms, [byte[]]$keys = @($RCTRL, $RALT)) { foreach ($k in $keys) { [Keys]::Down($k) }; Start-Sleep -Milliseconds $ms; foreach ($k in $keys) { [Keys]::Up($k) } }

$fake = $null; $port = $null; $started = @()   # only what this script starts is stopped at the end

function Start-Cue($voiceAsk) {
  $cfg = Join-Path $OutDir 'config'; Remove-Item -Recurse -Force $cfg -ErrorAction SilentlyContinue; New-Item -ItemType Directory $cfg | Out-Null
  Set-Content -Encoding ASCII (Join-Path $cfg 'settings.json') ('{"voice_ask":' + $voiceAsk + '}')
  Remove-Item $log -ErrorAction SilentlyContinue
  $env:CUE_CONFIG_DIR = $cfg; $env:CUE_VOICE_FILE = $wav; $env:CUE_LLM_BASE_URL = "http://127.0.0.1:$port/v1"; $env:CUE_API_KEY = 'sk-good'
  $p = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $OutDir 'out.log') -WindowStyle Hidden
  Remove-Item Env:CUE_CONFIG_DIR, Env:CUE_VOICE_FILE, Env:CUE_LLM_BASE_URL, Env:CUE_API_KEY
  $script:started += $p
  $p
}

try {
  $fake = Start-Process -FilePath $py -ArgumentList @('tests\fake_llm.py') -WorkingDirectory $sidecarDir -PassThru -RedirectStandardOutput (Join-Path $OutDir 'fake.out') -WindowStyle Hidden
  foreach ($i in 1..50) { $t = Get-Content -Raw (Join-Path $OutDir 'fake.out') -ErrorAction SilentlyContinue; if ($t -match '"port":\s*(\d+)') { $port = $Matches[1]; break }; Start-Sleep -Milliseconds 100 }
  if (-not $port) { throw 'fake model server did not start' }
  $c = Start-Cue 'true'
  Check 'cue starts' (Wait-Log 'sidecar ready' 60)
  Start-Sleep -Seconds 1

  Hold 120   # a tap, e.g. another app's Ctrl+Alt shortcut
  Start-Sleep -Seconds 1
  Check 'a quick tap does not listen' (-not ((Get-Content -Raw $log) -match 'voice down'))

  Hold 900 @($LCTRL, $RALT)   # left Ctrl + right Alt is what AltGr sends
  Hold 900 @($LCTRL, $LALT)   # the left pair is not the gesture
  Start-Sleep -Seconds 1
  Check 'AltGr and the left Ctrl+Alt do not listen' (-not ((Get-Content -Raw $log) -match 'voice down'))

  Hold 6000
  Check 'holding Ctrl+Alt starts listening' (Wait-Log 'voice down' 5)
  $up = Wait-Log 'voice up held_ms=(\d+) text_len=(\d+)' 90
  Check 'letting go returns the words' ($up -and [int]$up[2] -gt 0) $(if ($up) { "held $($up[1]) ms, $($up[2]) characters" })
  $first = Wait-Log 'answer first id=\d+ after (\d+) ms' 60
  Check 'the words are asked and an answer starts' $first
  $done = Wait-Log 'answer done id=\d+ after (\d+) ms bullets=(\d+)\s+\[cue\] answer error=(\w+)' 30
  Check 'the answer completes without error' ($done -and $done[3] -eq 'false')
  Check 'the words are not in cue''s log' (-not ((Get-Content -Raw $log) -match 'worst of times|best of times'))

  Hold 400   # shorter than a deliberate question (0.7 s) once armed: listens, but asks nothing
  $n = ([regex]::Matches((Get-Content -Raw $log), 'answer first')).Count
  Start-Sleep -Seconds 6
  Check 'a hold under 0.7 s asks nothing' (([regex]::Matches((Get-Content -Raw $log), 'answer first')).Count -eq $n)
  Copy-Item $log (Join-Path $OutDir 'cue-on.log') -Force
  Stop-Process -Id $c.Id -Force; Start-Sleep -Seconds 1

  $c = Start-Cue 'false'
  Check 'switched off: cue starts' (Wait-Log 'sidecar ready' 60)
  Start-Sleep -Seconds 1
  Hold 1500
  Start-Sleep -Seconds 2
  Check 'switched off: holding Ctrl+Alt does nothing' (-not ((Get-Content -Raw $log) -match 'voice down'))
} finally {
  foreach ($p in $started) { try { if (-not $p.HasExited) { $p.Kill() } } catch {} }
  foreach ($k in @($LCTRL, $LALT, $RCTRL, $RALT)) { [Keys]::Up($k) }
  if ($fake -and -not $fake.HasExited) { $fake.Kill() }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
Write-Host ("`n{0}/{1} checks passed" -f ($results.Count - $bad), $results.Count)
exit $bad
