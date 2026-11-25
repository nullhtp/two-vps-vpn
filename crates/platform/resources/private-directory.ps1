$ErrorActionPreference = 'Stop'
$p = $env:TVPN_STATE_PATH
$me = [Security.Principal.WindowsIdentity]::GetCurrent().User
if (-not [IO.Directory]::Exists($p)) {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($me)
    $acl.SetAccessRuleProtection($true, $false)
    $rule = [Security.AccessControl.FileSystemAccessRule]::new(
        $me, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow')
    $acl.AddAccessRule($rule)
    [void][IO.Directory]::CreateDirectory($p, $acl)
}
$acl = [IO.Directory]::GetAccessControl($p)
if ($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -ne $me.Value) { exit 1 }
$allowed = @($me.Value, 'S-1-5-18', 'S-1-5-32-544', 'S-1-3-0')
foreach ($rule in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
    if ($rule.AccessControlType -eq 'Allow' -and $rule.IdentityReference.Value -notin $allowed) { exit 1 }
}
