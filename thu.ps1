$ErrorActionPreference='Continue'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
choco install brave -y --no-progress | Select-Object -Last 1
$b=$null; for($i=0;$i -lt 30 -and !$b;$i++){ $b=@("$env:ProgramFiles","${env:ProgramFiles(x86)}","$env:LOCALAPPDATA") | ForEach-Object { "$_\BraveSoftware\Brave-Browser\Application\brave.exe" } | Where-Object { Test-Path $_ } | Select-Object -First 1; if(!$b){Start-Sleep 2} }
"Brave: $b"
$only='MAP * ~NOTFOUND, EXCLUDE 127.0.0.1, EXCLUDE *.youtube.com, EXCLUDE youtube.com, EXCLUDE youtu.be, EXCLUDE *.youtube-nocookie.com, EXCLUDE *.ytimg.com, EXCLUDE *.googlevideo.com, EXCLUDE *.ggpht.com, EXCLUDE *.googleusercontent.com, EXCLUDE *.gstatic.com, EXCLUDE *.googleapis.com, EXCLUDE accounts.google.com, EXCLUDE accounts.youtube.com, EXCLUDE www.google.com, EXCLUDE *.doubleclick.net, EXCLUDE *.googlesyndication.com, EXCLUDE *.googleadservices.com, EXCLUDE adservice.google.com, EXCLUDE *.2mdn.net, EXCLUDE *.brave.com, EXCLUDE *.bravesoftware.com'
$cu='--no-first-run --no-default-browser-check --disable-sync --hide-crash-restore-bubble --autoplay-policy=no-user-gesture-required --disable-backgrounding-occluded-windows --window-size=600,400 --window-position=0,0'
$f1='--disable-features=CalculateNativeWinOcclusion,RemoveRedirectionBitmap'
$f2="$f1,Translate,SpareRendererForSitePerProcess"
$t=[ordered]@{
 'A-nhu-ban-cu'="$cu $f1"
 'B-cong-0'="$cu $f1 --remote-debugging-port=0"
 'C-chi-YouTube'="$cu $f1 --host-resolver-rules=`"$only`""
 'D-ngon-ngu-gop'="$cu $f2 --force-dark-mode --lang=vi --process-per-site"
 'E-tat-ca'="$cu $f2 --force-dark-mode --lang=vi --process-per-site --remote-debugging-port=0 --host-resolver-rules=`"$only`""
}
Start-Process python -ArgumentList 'srv.py' -RedirectStandardOutput sv.txt -NoNewWindow; Start-Sleep 2
foreach($v in 'jNQXAC9IVRw','9QVmDlO1JlU'){ foreach($k in $t.Keys){
  $n="$k-$v"; $p="$env:TEMP\p-$n"
  Start-Process $b -ArgumentList "--app=`"http://127.0.0.1:8123/?n=$n&v=$v`" --user-data-dir=`"$p`" $($t[$k])"
  Start-Sleep 19
  $m=New-Object Drawing.Bitmap 600,400; [Drawing.Graphics]::FromImage($m).CopyFromScreen(0,0,0,0,$m.Size); $s=New-Object IO.MemoryStream; $m.Save($s,[Drawing.Imaging.ImageFormat]::Jpeg)
  $x=[Convert]::ToBase64String($s.ToArray()); "ANH-BAT-DAU $n"; for($i=0;$i -lt $x.Length;$i+=4000){'A64:'+$x.Substring($i,[Math]::Min(4000,$x.Length-$i))}; "ANH-KET-THUC $n"
  Get-Process brave -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2
}}
'== 1.'; Get-Content sv.txt; '##[group]'
exit 0
