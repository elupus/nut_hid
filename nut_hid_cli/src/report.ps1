$ProgressPreference = 'SilentlyContinue'
$ErrorActionPreference = 'SilentlyContinue'

function Show-Events($title, $filter, $count, $match) {
    "`n== $title"
    $events = Get-WinEvent -FilterHashtable $filter | Where-Object Message -Match $match |
        Select-Object -First $count | Sort-Object TimeCreated
    if (-not $events) { 'none' }
    foreach ($event in $events) {
        "$($event.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss')) $($event.LevelDisplayName): $($event.Message -replace '\s+', ' ')"
    }
}

"`n== Windows"
$os = Get-CimInstance Win32_OperatingSystem
"Version:  $($os.Caption) $($os.Version)"
"Started:  $($os.LastBootUpTime.ToString('yyyy-MM-dd HH:mm:ss'))"
"Now:      $((Get-Date).ToString('yyyy-MM-dd HH:mm:ss'))"
foreach ($battery in Get-CimInstance Win32_Battery) {
    "Battery:  $($battery.Name), $($battery.EstimatedChargeRemaining)%, status $($battery.BatteryStatus)"
}

Show-Events 'Driver events' @{ LogName = 'Application'; ProviderName = 'NutHid' } 50 '.'
Show-Events 'Driver crashes' @{ LogName = 'System'; Id = 10110, 10111, 10112 } 10 'NUT HID'
Show-Events 'Power events' @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Kernel-Power'; Id = 41, 42, 107, 109, 524 } 10 '.'
