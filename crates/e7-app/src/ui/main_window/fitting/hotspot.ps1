# 独立工作进程。停止按钮和主程序退出都会关闭输入管道。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$journal = $env:E7_HOTSPOT_STATE
$net = [Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime]
$sharing = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime]
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$finished = [Console]::OpenStandardInput().ReadAsync([byte[]]::new(1),0,1)
function Send-Status($kind,$text) {
    try { [Console]::WriteLine("$kind $($text -replace '[\r\n]+',' ')") } catch [IO.IOException] { }
}
function Check-Stop { if ($finished.IsCompleted) { throw '已取消' } }
function Save-State {
    $tmp = "$journal.tmp"
    [IO.File]::WriteAllText($tmp, ($state | ConvertTo-Json -Compress))
    if ([IO.File]::Exists($journal)) { [IO.File]::Replace($tmp,$journal,"$journal.bak"); [IO.File]::Delete("$journal.bak") }
    else { [IO.File]::Move($tmp,$journal) }
}
function Invoke-Core($path,$method='GET',$body='') {
    if (!$script:core) { throw '请启动 Clash Verge Rev 后重试还原' }
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $script:core, [IO.Pipes.PipeDirection]::InOut, [IO.Pipes.PipeOptions]::Asynchronous, [Security.Principal.TokenImpersonationLevel]::Identification)
    try {
        $pipe.Connect(2200)
        $utf = [Text.Encoding]::UTF8
        $length = $utf.GetByteCount($body)
        $bytes = $utf.GetBytes("$method $path HTTP/1.0`r`nHost: localhost`r`nContent-Type: application/json`r`nContent-Length: $length`r`nConnection: close`r`n`r`n$body")
        $pipe.Write($bytes,0,$bytes.Length)
        $read = [IO.StreamReader]::new($pipe).ReadToEndAsync()
        if (!$read.Wait(6500)) { throw 'Clash 响应超时' }
        $header,$json = $read.Result -split "`r`n`r`n",2
        if ($header -notmatch '^HTTP/1.\d 20\d') {
            if ($path -like '*/delay?*') { return }
            throw "Clash 请求失败 $($header.Split(' ')[1])"
        }
        if ($json) { $json | ConvertFrom-Json }
    } finally { $pipe.Dispose() }
}
function Get-Manager($alias) {
    $nic = Get-NetAdapter -Name $alias -ErrorAction SilentlyContinue
    if (!$nic) { return }
    $id = [guid]$nic.InterfaceGuid
    $profile = $net::GetConnectionProfiles() | Where-Object { $_.NetworkAdapter.NetworkAdapterId -eq $id } | Select-Object -First 1
    if ($profile) { $sharing::CreateFromConnectionProfile($profile) }
}
function Set-Sharing($manager,$enabled) {
    $op = if ($enabled) { $manager.StartTetheringAsync() } else { $manager.StopTetheringAsync() }
    $type = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringOperationResult,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime]
    $method = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.IsGenericMethod -and $_.GetGenericArguments().Count -eq 1 } | Select-Object -First 1
    $task = $method.MakeGenericMethod($type).Invoke($null,@($op))
    if (!$task.Wait(25000)) { $op.Cancel(); throw 'Windows 热点切换超时' }
    if ($task.Result.Status -ne 'Success') { throw "系统热点操作失败 $($task.Result.Status) $($task.Result.AdditionalErrorMessage)" }
}
function Set-Node($name) {
    $path = '/proxies/' + [uri]::EscapeDataString($state.group)
    Invoke-Core $path PUT (@{name=$name} | ConvertTo-Json -Compress)
    if ((Invoke-Core $path).now -cne $name) { throw '节点切换未生效' }
}
function Select-Line($config) {
    # 只处理规则模式的末尾 MATCH，已手选的固定线路保持原样。
    if ($config.mode -ne 'rule') { return }
    $last = (Invoke-Core '/rules').rules[-1]
    if ($last.type -ne 'Match') { return }
    $proxies = (Invoke-Core '/proxies').proxies
    $group = $proxies.($last.proxy)
    if ($group.type -ne 'Selector' -or $proxies.($group.now).type -notin 'Fallback','URLTest','LoadBalance') { return }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $candidates = @($proxies.($group.now).now) + @($group.all) | Select-Object -Unique
    foreach ($node in $candidates) {
        if ($watch.Elapsed.TotalSeconds -gt 22) { break }
        if (!$node -or $node -notin $group.all -or !$proxies.$node -or $proxies.$node.all -or $proxies.$node.type -in 'Direct','Reject','Pass','Compatible') { continue }
        $url = '/proxies/' + [uri]::EscapeDataString($node) + '/delay?timeout=2500&expected=200&url=https%3A%2F%2Fak-live-version.game.playstove.com%2F'
        for ($i=0; $i -lt 3; $i++) {
            Check-Stop
            if (!(Invoke-Core $url).delay) { break }
        }
        if ($i -eq 3) {
            Check-Stop
            $state.group = $last.proxy
            $state.previous = $group.now
            $state.selected = $node
            if ((Invoke-Core ('/proxies/' + [uri]::EscapeDataString($state.group))).now -cne $state.previous) { $state.selected=''; return }
            Save-State
            Set-Node $node
            return
        }
    }
}
function Restore-Network {
    $errors = @()
    if ($state.hotspot) {
        try {
            Send-Status progress '关闭 Windows 移动热点'
            $m = Get-Manager $state.adapter
            if (!$m) {
                $profile = $net::GetInternetConnectionProfile()
                if ($profile) { $m = $sharing::CreateFromConnectionProfile($profile) }
            }
            if (!$m) { throw '未找到活动的网络共享配置，请先手动关闭移动热点' }
            if ($m.TetheringOperationalState -ne 'Off') {
                if (!$manager -and (!(Get-Manager $state.adapter) -or $state.ssid -cne $m.GetCurrentAccessPointConfiguration().Ssid)) { throw '共享网卡已变化，请先手动关闭移动热点' }
                Set-Sharing $m $false
            }
            $state.hotspot = $false
            Save-State
        } catch { $errors += $_.Exception.Message }
    }
    if ($state.selected) {
        try {
            Send-Status progress '检查并恢复原线路'
            $group = Invoke-Core ('/proxies/' + [uri]::EscapeDataString($state.group))
            if ($group.now -ceq $state.selected) { Set-Node $state.previous }
            $state.selected = ''
            Save-State
        } catch { $errors += $_.Exception.Message }
    }
    if ($state.tun) {
        try {
            Send-Status progress '还原 TUN 设置'
            $cfg = Invoke-Core '/configs'
            if ($cfg.tun.enable -and (!$state.adapter -or $cfg.tun.device -eq $state.adapter)) {
                Invoke-Core '/configs' PATCH '{"tun":{"enable":false}}'
                if ((Invoke-Core '/configs').tun.enable) { throw 'TUN 关闭失败' }
            }
            $state.tun = $false
            Save-State
        } catch { $errors += $_.Exception.Message }
    }
    if ($errors.Count) { throw ($errors -join ' · ') }
    Send-Status progress '清理本次网络还原记录'
    [IO.File]::Delete($journal)
}
function Start-Session {
    Send-Status progress '检查网络连接与移动热点'
    $profile = $net::GetInternetConnectionProfile()
    if (!$profile) { throw '请先连接电脑网络' }
    if ($sharing::CreateFromConnectionProfile($profile).TetheringOperationalState -ne 'Off') { throw '已有移动热点运行，请先关闭原热点' }
    if ($script:core) {
        Send-Status progress '检查 Clash 服务与 TUN 设置'
        $cfg = Invoke-Core '/configs'
        Check-Stop
        if (!$cfg.tun.enable) {
            $state.tun = $true
            Save-State
            Invoke-Core '/configs' PATCH '{"tun":{"enable":true}}'
        }
        $state.adapter = (Invoke-Core '/configs').tun.device
        if (!$state.adapter) { throw '未找到 Clash TUN，请检查服务模式' }
        Send-Status progress '等待虚拟网卡与路由就绪'
    } else {
        Send-Status progress '复用已开启的 TUN，保留代理设置'
    }
    for ($i=0; $i -lt 12; $i++) {
        Check-Stop
        $script:manager = Get-Manager $state.adapter
        if ($manager -and (Get-NetRoute -InterfaceAlias $state.adapter -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.DestinationPrefix -in '0.0.0.0/0','0.0.0.0/1','0.0.0.0/2' })) { break }
        Start-Sleep -Milliseconds 350
    }
    if ($i -eq 12) { throw 'TUN 路由未就绪，请检查代理工具的自动路由设置' }
    if ($script:core) {
        Send-Status progress '检查游戏线路，自动选线时测试延迟'
        Select-Line $cfg
    }
    Check-Stop
    if ($manager.TetheringOperationalState -ne 'Off') { throw '移动热点已被其他程序开启' }
    $state.ssid = $manager.GetCurrentAccessPointConfiguration().Ssid
    $state.hotspot = $true
    Save-State
    Send-Status progress '启动 Windows 移动热点'
    Set-Sharing $manager $true
    $ssid = $state.ssid
    $line = if ($state.selected) { $state.selected } else { '沿用当前线路' }
    $lastCount = -1
    while (!$finished.IsCompleted -and $manager.TetheringOperationalState -eq 'On') {
        $count = $manager.ClientCount
        if ($lastCount -ne $count) {
            Send-Status on "$count $ssid · $line"
            $lastCount = $count
        }
        [void]$finished.Wait(2000)
        if (!$finished.IsCompleted -and !(Get-NetAdapter -Name $state.adapter -ErrorAction SilentlyContinue | Where-Object Status -eq 'Up')) {
            throw 'TUN 网卡已断开，停止共享'
        }
    }
}
$lock = [Threading.Mutex]::new($false,'Local\E7ShopBotHotspot')
try { $owned = $lock.WaitOne(0) } catch [Threading.AbandonedMutexException] { $owned = $true }
if (!$owned) { Send-Status error '其他窗口正在使用或还原热点'; return }
try {
    $pipes = @([IO.Directory]::EnumerateFiles('\\.\pipe\', 'verge-mihomo-*') | ForEach-Object { [IO.Path]::GetFileName($_) } | Where-Object { $_ -match '^verge-mihomo-(production|sidecar-release)-' })
    if ($pipes.Count -eq 1) { $script:core = $pipes[0] }
    if ([IO.File]::Exists($journal)) {
        $state = [IO.File]::ReadAllText($journal) | ConvertFrom-Json
        Restore-Network
        Send-Status off '上次热点已还原'
        return
    }
    if ($env:E7_HOTSPOT_RECOVER) { Send-Status off '无需还原'; return }
    $state = @{tun=$false; adapter=''; hotspot=$false; group=''; previous=''; selected=''}
    Check-Stop
    if (!$script:core) {
        # 只看已启用的常见代理虚拟网卡，不读取代理配置、进程列表或浏览记录。
        $adapters = @([Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() | Where-Object {
            $_.OperationalStatus -eq 'Up' -and $_.Name -match '^(Mihomo|Clash|Meta|sing-box|singbox|v2rayN|hiddify|nekoray|NekoBox|tun)[-_ ]?\d*$' -and
            $_.Description -match 'Wintun|sing-box|Mihomo|Clash|Tunnel|Virtual|TUN Adapter'
        })
        Check-Stop
        if (!$adapters.Count) { Send-Status unavailable '未检测到可用的代理通道，请先开启代理工具的 TUN 模式。'; return }
        if ($adapters.Count -gt 1) { Send-Status unavailable '检测到多个代理通道，请只保留一个 TUN 后重试。'; return }
        $state.adapter = $adapters[0].Name
    }
    try { Start-Session } finally {
        Send-Status restore '检查需要还原的网络设置'
        if ([IO.File]::Exists($journal)) { Restore-Network }
    }
    Send-Status off '热点已关闭，网络已还原'
} catch {
    if ($_.Exception.Message -eq '已取消') { Send-Status off '已取消并还原' }
    else { Send-Status error $_.Exception.Message }
} finally { $lock.ReleaseMutex(); $lock.Dispose() }
