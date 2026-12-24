# Starts Cairn in Hyper-V without a window, types commands and prints the answers.
#   hyperv.ps1 -Disk cairn.vhdx [-Commands 'hello','status'] [-Picture screen.png]
# A command such as 'clock\ry' also answers a question. 'keys:hello' types on the machine's
# own keyboard instead of the serial port.
# It makes a machine of its own, "Cairn test", with no network, and removes it at the end.
# You have to be in the group "Hyper-V Administrators". disk.sh makes the disk.
param([Parameter(Mandatory)][string]$Disk, [string[]]$Commands = @('hello'), [string]$Picture, [int]$Wait = 40, [int]$Processors = 1, [string]$Memory = '256MB')
$ErrorActionPreference = 'Stop'
if ($Memory -notmatch '^(\d+)(MB|GB)$') { throw "-Memory is a number with MB or GB, such as 256MB" }
$bytesOfMemory = [int64]$Matches[1] * $(if ($Matches[2] -eq 'MB') { 1MB } else { 1GB })
if ($Picture) { $Picture = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Picture) }
$name = 'Cairn test'; $id = "cairn-$PID"
if (Get-VM -Name $name -ErrorAction SilentlyContinue) { throw "there is already a machine called '$name'. If a run of this was cut off, remove it: Stop-VM '$name' -TurnOff -Force; Remove-VM '$name' -Force" }
$vm = New-VM -Name $name -Generation 2 -MemoryStartupBytes $bytesOfMemory -NoVHD
try {
    Get-VMNetworkAdapter -VM $vm | Remove-VMNetworkAdapter
    Set-VM -VM $vm -StaticMemory -ProcessorCount $Processors -CheckpointType Disabled -AutomaticStopAction TurnOff -AutomaticStartAction Nothing
    $drive = Add-VMHardDiskDrive -VM $vm -Path (Resolve-Path $Disk).Path -Passthru
    Set-VMFirmware -VM $vm -EnableSecureBoot Off -FirstBootDevice $drive
    Set-VMComPort -VM $vm -Number 1 -Path "\\.\pipe\$id"
    Start-VM -VM $vm
    $pipe = New-Object IO.Pipes.NamedPipeClientStream('.', $id, 'InOut', 'Asynchronous'); $pipe.Connect(10000)
    $buffer = New-Object byte[] 4096; $script:reading = $null; $clock = [Diagnostics.Stopwatch]::StartNew()
    function Read-Until([int]$seconds) {
        $text = ''; $end = $clock.Elapsed.TotalSeconds + $seconds
        while ($clock.Elapsed.TotalSeconds -lt $end) {
            if (-not $script:reading) { $script:reading = $pipe.ReadAsync($buffer, 0, 4096) }
            if ($script:reading.Wait(200)) {
                $n = $script:reading.Result; $script:reading = $null
                if ($n -eq 0) { return $text + '<ENDED>' }
                $text += [Text.Encoding]::ASCII.GetString($buffer, 0, $n)
                if ($text -match "\r\n> $") { return $text }
            }
        }
        $text + '<TIMEOUT>'
    }
    function Save-Picture([string]$path) {
        $ns = @{ Namespace = 'root\virtualization\v2' }
        $system = Get-WmiObject @ns -Class Msvm_ComputerSystem -Filter "Name='$($vm.Id)'"
        $settings = $system.GetRelated('Msvm_VirtualSystemSettingData') | Select-Object -First 1
        $head = $system.GetRelated('Msvm_VideoHead') | Select-Object -First 1
        $w, $h = [int]$head.CurrentHorizontalResolution, [int]$head.CurrentVerticalResolution
        $data = (Get-WmiObject @ns -Class Msvm_VirtualSystemManagementService).GetVirtualSystemThumbnailImage($settings.Path, $w, $h).ImageData
        if (-not $data -or $data.Length -lt $w * $h * 2) { return "no picture: $w x $h, $($data.Length) bytes" }
        # Two bytes for each dot, 5 bits red, 6 green, 5 blue.
        Add-Type -AssemblyName System.Drawing
        $image = New-Object Drawing.Bitmap($w, $h, [Drawing.Imaging.PixelFormat]::Format16bppRgb565)
        $bits = $image.LockBits((New-Object Drawing.Rectangle(0, 0, $w, $h)), [Drawing.Imaging.ImageLockMode]::WriteOnly, $image.PixelFormat)
        for ($y = 0; $y -lt $h; $y++) { [Runtime.InteropServices.Marshal]::Copy($data, $y * $w * 2, [IntPtr]($bits.Scan0.ToInt64() + $y * $bits.Stride), $w * 2) }
        $image.UnlockBits($bits); $image.Save($path, [Drawing.Imaging.ImageFormat]::Png); "picture: $w x $h"
    }
    $out = Read-Until $Wait; "[{0:N1} s] {1}" -f $clock.Elapsed.TotalSeconds, $out
    if ($out -match '> $') {
        foreach ($c in $Commands) {
            if ($c -like 'keys:*') {
                $keyboard = (Get-WmiObject -Namespace root\virtualization\v2 -Class Msvm_ComputerSystem -Filter "Name='$($vm.Id)'").GetRelated('Msvm_Keyboard') | Select-Object -First 1
                $r = $keyboard.TypeText($c.Substring(5)).ReturnValue; $null = $keyboard.TypeKey(13); $out = Read-Until 5; "[keyboard, result $r] $out"; continue
            }
            $bytes = [Text.Encoding]::ASCII.GetBytes($c.Replace('\r', "`r") + $(if ($c -match '\\r.$') { '' } else { "`r" })); $before = $clock.Elapsed.TotalSeconds
            $pipe.Write($bytes, 0, $bytes.Length); $out = Read-Until 25
            "[took {0:N1} s] {1}" -f ($clock.Elapsed.TotalSeconds - $before), $out
        }
    }
    "state: $((Get-VM -Name $name).State)  processor: $((Get-VM -Name $name).CPUUsage)%"
    if ($Picture) { Save-Picture $Picture }
} finally {
    if ($pipe) { $pipe.Dispose() }
    Stop-VM -VM $vm -TurnOff -Force -WarningAction SilentlyContinue -ErrorAction SilentlyContinue
    Remove-VM -VM $vm -Force
}
