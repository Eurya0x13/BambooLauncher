param(
    [Microsoft.Win32.RegistryKey]$Classes = (
        [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Classes')
    )
)

$ErrorActionPreference = 'Stop'
$prog = 'BambooLauncher.ModrinthPack'
$list = '.mrpack\OpenWithProgids'
$existing = $Classes.OpenSubKey($prog)
if ($existing) {
    try {
        if ($existing.GetValue('BambooManaged') -ne '1') {
            throw 'Existing ProgID is not owned by Bamboo'
        }
    } finally {
        $existing.Close()
    }
}

$app = $command = $options = $null
try {
    if ($env:BAMBOO_ASSOCIATE -eq '1') {
        $app = $Classes.CreateSubKey($prog)
        $app.SetValue('BambooManaged','1')
        $app.SetValue('','Bamboo Launcher')
        $command = $app.CreateSubKey('shell\open\command')
        $command.SetValue('',('"' + $env:BAMBOO_EXE + '" --open "%1"'))
        $options = $Classes.CreateSubKey($list)
        $options.SetValue($prog,'')
    } else {
        $options = $Classes.OpenSubKey($list,$true)
        if ($options) { $options.DeleteValue($prog,$false) }
        $Classes.DeleteSubKeyTree($prog,$false)
    }
} finally {
    foreach ($key in $command, $options, $app) {
        if ($key) { $key.Close() }
    }
}
