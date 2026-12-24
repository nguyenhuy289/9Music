# Chạy thử 9Music trên Windows thật với Brave và YouTube thật, chụp màn hình từng bước.
# LOG_ANH=1: in ảnh thu nhỏ (base64) vào nhật ký để xem khi không tải được artifact.
$ErrorActionPreference = 'Continue'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Name U -Namespace W -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
'@
[W.U]::SetProcessDPIAware() | Out-Null
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force -ErrorAction Stop } catch { "Giữ độ phân giải cũ: $_" }

function Chup($ten) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $m = New-Object Drawing.Bitmap $b.Width, $b.Height
  [Drawing.Graphics]::FromImage($m).CopyFromScreen(0, 0, 0, 0, $m.Size)
  $m.Save("$pwd\anh\$ten.png")
  if ($env:LOG_ANH -eq '1') {
    $w = [Math]::Min(1200, $b.Width); $h = [int]([Math]::Min(800, $b.Height))
    $n = $m.Clone((New-Object Drawing.Rectangle 0, 0, $w, $h), $m.PixelFormat)
    $s = New-Object IO.MemoryStream
    $c = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'
    $p = New-Object Drawing.Imaging.EncoderParameters 1
    $p.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality), 55L
    $n.Save($s, $c, $p)
    $t = [Convert]::ToBase64String($s.ToArray())
    "ANH-BAT-DAU $ten"
    for ($i = 0; $i -lt $t.Length; $i += 4000) { 'A64:' + $t.Substring($i, [Math]::Min(4000, $t.Length - $i)) }
    "ANH-KET-THUC $ten"
  }
}
function Bam($x, $y) { [W.U]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 300; [W.U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [W.U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
function Tinh {
  Get-Process brave, 9Music -ErrorAction SilentlyContinue | Group-Object Name | ForEach-Object { '{0}: {1} tiến trình, riêng {2:N0} MB, tính cả phần dùng chung {3:N0} MB' -f $_.Name, $_.Count, (($_.Group | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB), (($_.Group | Measure-Object WorkingSet64 -Sum).Sum / 1MB) }
}

New-Item -ItemType Directory -Force anh | Out-Null
choco install brave -y --no-progress | Select-Object -Last 2

'== 1. Mở kèm link =='
Start-Process .\9Music.exe 'https://www.youtube.com/watch?v=jNQXAC9IVRw'; Start-Sleep 5
$app = (Get-Process 9Music).MainWindowHandle
[W.U]::MoveWindow($app, 0, 0, 1180, 780, $true) | Out-Null
Start-Sleep 30; Chup '1-link'; Tinh

'== 2. Tìm trên trang YouTube (không có khoá) =='
[W.U]::SetForegroundWindow($app) | Out-Null; Bam 300 76; Start-Sleep 1
[Windows.Forms.SendKeys]::SendWait('^a'); [Windows.Forms.SendKeys]::SendWait('nhac bolero~'); Start-Sleep 25
Chup '2-tim'; Tinh

'== 3. Bấm một kết quả =='
Bam 160 330; Start-Sleep 8
[W.U]::SetCursorPos(1500, 900) | Out-Null; Start-Sleep 1; Chup '3-chon'; Tinh

'== 3b. Cuộn xuống rồi bấm vào tên bài khác =='
[W.U]::SetCursorPos(300, 400) | Out-Null; [W.U]::mouse_event(0x800, 0, 0, [uint32]([uint64]4294967296 - 600), [UIntPtr]::Zero); Start-Sleep 3; Chup '3a-cuon'
Bam 480 420; Start-Sleep 8
[W.U]::SetCursorPos(1500, 900) | Out-Null; Start-Sleep 1; Chup '3b-chon-tiep'

'== 3c. Brave của khung phát mở thêm cửa sổ trình duyệt thì app phải đóng =='
$b = @("$env:ProgramFiles\BraveSoftware\Brave-Browser\Application\brave.exe", "$env:LOCALAPPDATA\BraveSoftware\Brave-Browser\Application\brave.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
Start-Process $b "--user-data-dir=`"$env:LOCALAPPDATA\9Music\TrinhPhat`" --new-window https://example.com"; Start-Sleep 10; Chup '3c-cua-so-la'

'== 3d. Nút Đăng nhập trong khung phát: cửa sổ đăng nhập phải được giữ lại =='
Bam 850 190; Start-Sleep 12; Chup '3d-dang-nhap'
Get-Process brave -ErrorAction SilentlyContinue | Where-Object MainWindowTitle | ForEach-Object { 'Cửa sổ: ' + $_.MainWindowTitle }

'== 4. Thu nhỏ, mở lại, đóng =='
$sh = New-Object -ComObject Shell.Application; $sh.MinimizeAll(); Start-Sleep 2; Chup '4-thu-nho'; $sh.UndoMinimizeAll(); Start-Sleep 2; Chup '5-mo-lai'
(Get-Process 9Music).CloseMainWindow() | Out-Null; Start-Sleep 6
"Brave còn chạy: $(@(Get-Process brave -ErrorAction SilentlyContinue).Count)"
'== data.json =='; Get-Content -Encoding UTF8 "$env:APPDATA\9Music\data.json"
'== nhatky.txt =='; Get-Content -Encoding UTF8 "$env:APPDATA\9Music\nhatky.txt"
exit 0
