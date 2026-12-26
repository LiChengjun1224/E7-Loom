#Requires -Version 7.0
param([Parameter(Mandatory)][string]$Manifest, [Parameter(Mandatory)][string]$Apk, [switch]$Direct, [string]$FribbelsArtifacts)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot -Parent
$meta=Get-Content -LiteralPath $Manifest -Raw | ConvertFrom-Json -AsHashtable
function Read-Database([string]$Name) {
    $stream=[IO.File]::OpenRead((Join-Path $root "assets/$Name.json.gz"))
    $reader=[IO.StreamReader]::new([IO.Compression.GZipStream]::new($stream,[IO.Compression.CompressionMode]::Decompress))
    try { $reader.ReadToEnd() | ConvertFrom-Json -AsHashtable } finally { $reader.Dispose() }
}
$db=Read-Database 'heroes'
if($FribbelsArtifacts){
    $aliases=[ordered]@{}
    $records=Get-Content -LiteralPath $FribbelsArtifacts -Raw | ConvertFrom-Json -AsHashtable
    foreach($record in ($records.Values | Sort-Object code)){
        if($record.code -in $db.artifactCatalogIds){$aliases[$record.code]=$record.name}
    }
    if($aliases.Count -lt 200){throw 'Incomplete Fribbels artifact data'}
    [IO.File]::WriteAllText((Join-Path $root 'assets/artifact-aliases.json'),($aliases | ConvertTo-Json))
}
$extra=Read-Database 'hero-supplement'
$faces=@{}
foreach($hero in $extra.Values){ $faces[$hero.code]=$hero.code }
foreach($hero in $db.characters.Values){ $faces[$hero.code]=$hero.face }
$sources=@{}
foreach($id in $faces.Keys){
    $sources["hero/$id"]=@("face/$($faces[$id])_s.png",$meta.portraits[$id],$null)
}
foreach($item in $db.equipItems.Values){
    if($item.type -notin 'weapon','helm','armor','neck','ring','boot'){continue}
    $key=$item.icon
    $sources["item/$key"]=@("item/$key.png",$meta.equipmentIcons[$key],"assets/equipment-library/items/$key.webp")
}
foreach($element in 'fire','water','earth','light','dark','aether'){
    $sources["element/$element"]=@("img/element_${element}_icon.png",$null,$null)
}
foreach($sign in ($db.characterStats.Values.zodiac | Sort-Object -Unique)){
    $sources["zodiac/$sign"]=@("img/cm_icon_zodiac_$sign.png",$null,$null)
}
foreach($symbol in 'star','star_j','arti_public'){
    $sources["symbol/$symbol"]=@("img/cm_icon_$symbol.png",$null,$null)
}
$fallback=@{
    icon_art0251='7FFD904924A25D293559F00CDF86970400A6C1C5BF2B215230A0E0F9DF1C1D3C'
    icon_art0252='04C91FC4C972A0C8F37213193C8B878AA1AC82C8ED4944468B66E812D7540F60'
    icon_art0254='10ABCC33E55E2B4EA12FDCF2B039517EC3F3FC7EF101B93F7D51E3C8622DD5FB'
    icon_eq_exclusive_c1162='E25AD4F9DDD8C6DF19291A5E9AD3DB5AF7669EDA94D8D2A248E29518F56E4171'
    icon_eq_exclusive_c1179='73529C59DA7486BFD898A7DDC86ADE71A817E450F494465C6E44CC1B403BC853'
    icon_eq_exclusive_c1180='0E6C159239C196C2D19981EC5E559A3737D5E73B693DA4AEDDB226EE69A30225'
    icon_eq_exclusive_c2009='9E9D95675FD375DA30BBA1E88B7F0588EC3B71BDAD67BDAFAFCE2FDA0D54E5C0'
    icon_eq_exclusive_c2046='3B9E4A450652203B567FB14CDD30DB0DBCDB7E498175D357B99B023F6A8C85B0'
    icon_eq_exclusive_c2053='744194FD9CB3E0D4C86952F255E6392FE3A34DA01CC81B071A0D5C40984AD111'
    icon_eq_exclusive_c2102='EF50A46DC189295974F0D7E37A61BD23B8358AB1A47098FCD27D7921EF8412EE'
    icon_eq_exclusive_c2128='0EC4E8874A37AFA1CB3155B932610A90EE086A591001918CD1D92C6FDC7D32A8'
    icon_eq_exclusive_c5016='D20024EB0992435CE838FE457C4CFE763C513EB1B0E2F4B37628BFC1E385C74D'
    icon_eq_exclusive_c5089='A5C4F5063A5B06EA218E40D2BECC3EB145BB98E71C4A408D4A2A193CE2C71876'
    icon_eq_exclusive_c5128='C053B47B0FBC9BC4DBA331206F1B3AC4A19C3584DB0F8C6372E40F3C866BC4FA'
    icon_eq_exclusive_c6024='D2E8219E7EC216C94D490EEB85C6E2F0576AFBC704FA1C02CDFF617B7632332C'
}
$bundle=[IO.Compression.ZipFile]::OpenRead((Resolve-Path $Apk).Path)
$buffer=[IO.MemoryStream]::new()
$output=[IO.Compression.ZipArchive]::new($buffer,[IO.Compression.ZipArchiveMode]::Create,$true)
$http=[Net.Http.HttpClientHandler]::new()
$http.UseProxy=!$Direct
$client=[Net.Http.HttpClient]::new($http)
$client.Timeout=[TimeSpan]::FromSeconds(15)
$counts=@{Local=0;Apk=0;Online=0}
try {
    $reader=[IO.StreamReader]::new($bundle.GetEntry('assets/artifact-library/sources.json').Open())
    try { $catalog=$reader.ReadToEnd() | ConvertFrom-Json -AsHashtable } finally { $reader.Dispose() }
    $hashes=@{}
    foreach($file in $catalog.files){ $hashes[$file.file]=$file.sha256 }
    foreach($item in $db.equipItems.Values){
        $key=$item.icon
        if($item.type -eq 'exclusive'){
            $sources["exclusive/$key"]=@("item/$key.png",@{sha256=$fallback[$key]},"assets/hero-library/detail/$key.webp")
        }elseif($item.id -in $db.artifactCatalogIds){
            $hash=$hashes["items/$key.webp"] ?? $fallback[$key]
            $sources["artifact/$key"]=@("item_arti/$key.png",@{sha256=$hash},"assets/artifact-library/items/$key.webp")
        }
    }
    foreach($key in ($sources.Keys | Sort-Object)){
        $relative,$remote,$entry=$sources[$key]
        if($key -notmatch '^[a-z]+/[a-zA-Z0-9_]+$' -or $relative -notmatch '^[a-z_]+/[a-zA-Z0-9_]+\.png$'){throw $key}
        $file=Join-Path $root "local-resources/icons/data/$relative"
        if([IO.File]::Exists($file)){
            $bytes=[IO.File]::ReadAllBytes($file)
            $counts.Local++
        }else{
            $hash=($remote.sha256 ?? '').ToLowerInvariant()
            if($hash -notmatch '^[0-9a-f]{64}$'){throw "Missing artwork: $key"}
            $bytes=$null
            foreach($path in $entry,"assets/hero-library/objects/$hash.bin"){
                if(!$path){continue}
                $found=$bundle.GetEntry($path)
                if(!$found){continue}
                $source=$found.Open()
                $scratch=[IO.MemoryStream]::new()
                try { $source.CopyTo($scratch) } finally { $source.Dispose() }
                $bytes=$scratch.ToArray()
                $scratch.Dispose()
                if([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)) -eq $hash){$counts.Apk++;break}
                $bytes=$null
            }
            if(!$bytes){
                $url=if($remote.size){"https://e7bot.top/api/client/account-heroes/files/$hash.webp"}else{"https://e7bot.top/api/assets/file/e7/data/$($relative.Replace('.png','.webp'))"}
                $bytes=$client.GetByteArrayAsync($url).GetAwaiter().GetResult()
                $counts.Online++
            }
            if(($remote.size -and $bytes.Length -ne $remote.size) -or [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)) -ne $hash){throw "Invalid artwork: $key"}
        }
        $asset=$output.CreateEntry($key,[IO.Compression.CompressionLevel]::NoCompression)
        $asset.LastWriteTime=[DateTimeOffset]'2026-01-01T00:00:00Z'
        $sink=$asset.Open()
        try {$sink.Write($bytes,0,$bytes.Length)} finally {$sink.Dispose()}
    }
} finally {
    $output.Dispose()
    $bundle.Dispose()
    $client.Dispose()
}
$destPath = Join-Path $root 'assets/ui/gear-art.zip'
$tmpPath = "$destPath.tmp"
[IO.File]::WriteAllBytes($tmpPath, $buffer.ToArray())
[IO.File]::Move($tmpPath, $destPath, $true)
$buffer.Dispose()
$counts
