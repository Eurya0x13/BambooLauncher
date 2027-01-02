# Run only against an isolated subtree. Never modify the actual shell associations.
$ErrorActionPreference = 'Stop'
$base = 'Software\BambooLauncher-Test-' + [guid]::NewGuid().ToString('N')
$root = [Microsoft.Win32.Registry]::CurrentUser
$classes = $root.CreateSubKey($base)
$prog = 'BambooLauncher.ModrinthPack'
$path = Join-Path $PSScriptRoot '../../../ui/src/desktop/mrpack.ps1'
$script = [scriptblock]::Create([IO.File]::ReadAllText($path))
$oldExe = $env:BAMBOO_EXE
$oldMode = $env:BAMBOO_ASSOCIATE
try {
    $extension = $classes.CreateSubKey('.mrpack')
    $extension.SetValue('', 'Original.Default')
    $list = $extension.CreateSubKey('OpenWithProgids')
    $list.SetValue('Previous.Handler', 'keep')
    $env:BAMBOO_EXE = 'C:\Program Files\Bamboo & Friends\Launcher.exe'
    foreach ($mode in '1', '1', '0', '0') {
        $env:BAMBOO_ASSOCIATE = $mode
        & $script -Classes $classes
        if ($extension.GetValue('') -ne 'Original.Default' -or
            $list.GetValue('Previous.Handler') -ne 'keep') {
            throw 'Another association changed'
        }
        $key = $classes.OpenSubKey($prog)
        if ($mode -eq '1') {
            $cmd = $key.OpenSubKey('shell\open\command')
            $expected = '"' + $env:BAMBOO_EXE + '" --open "%1"'
            if ($cmd.GetValue('') -cne $expected -or $null -eq $list.GetValue($prog)) {
                throw 'Missing or incorrectly quoted Open With command'
            }
            $cmd.Close()
            $key.Close()
        } elseif ($key -or $null -ne $list.GetValue($prog)) {
            throw 'Unregister left a stale handler'
        }
    }
    $other = $classes.CreateSubKey($prog)
    $other.SetValue('', 'Other application')
    foreach ($mode in '1', '0') {
        $env:BAMBOO_ASSOCIATE = $mode
        try {
            & $script -Classes $classes
            throw 'Expected a ProgID ownership error'
        } catch {
            if ($_.Exception.Message -ne 'Existing ProgID is not owned by Bamboo') {
                throw
            }
        }
        if ($other.GetValue('') -ne 'Other application') {
            throw 'Unmanaged handler changed'
        }
    }
} finally {
    $env:BAMBOO_ASSOCIATE = $oldMode
    $env:BAMBOO_EXE = $oldExe
    foreach ($item in $other, $list, $extension, $classes) {
        if ($item) { $item.Close() }
    }
    $root.DeleteSubKeyTree($base, $false)
}
