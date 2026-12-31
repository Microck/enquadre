param([string]$Root, $Tool)
$ErrorActionPreference='Stop'
$app=Join-Path $Root ('app/' + $Tool.executable)
$directory=Split-Path $app
switch ($Tool.name) {
    'enquadre' {
        $env:ENQUADRE_SETTINGS_DIR = Join-Path $Root 'settings'
        New-Item -ItemType Directory $env:ENQUADRE_SETTINGS_DIR | Out-Null
        Set-Content "$env:ENQUADRE_SETTINGS_DIR/settings.txt" @('onboarded on', 'shortcut 6 121')
    }
    {$_ -like 'ShareX*'} {
        $profile=Join-Path $directory 'ShareX'
        New-Item -ItemType Directory -Force $profile | Out-Null
        Copy-Item "$PSScriptRoot/configs/sharex-hotkeys.json" "$profile/HotkeysConfig.json" -Force
        [ordered]@{
            ShowStartScreen=$false;ShowIconPackPrompt=$false;AutoCheckUpdate=$false
            DefaultTaskSettings=@{AfterCaptureJob='AnnotateImage';ToolsSettings=@{ShowImageEditorSelector=$false;UseLegacyImageEditor=$false}}
        } | ConvertTo-Json -Depth 5 | Set-Content "$profile/ApplicationConfig.json"
    }
    'Greenshot' {
        @(';Portable benchmark config','[Core]','Language=en-US','IsFirstLaunch=False','UpdateCheckInterval=0',
          'RegionHotkey=Ctrl + Shift + F10','WindowHotkey=None','FullscreenHotkey=None','LastregionHotkey=None','IEHotkey=None',
          'Destinations=Editor','[Editor]','SuppressSaveDialogAtClose=True') | Set-Content "$directory/greenshot.ini"
    }
    'Flameshot' {
        @('[General]','captureActiveMonitor=true','','[Shortcuts]','TAKE_SCREENSHOT=Ctrl+Shift+F10') | Set-Content "$directory/flameshot.ini"
    }
    'Lightshot' {
        $key='HKCU:/Software/SkillBrains/Lightshot'
        New-Item -Force $key | Out-Null
        New-ItemProperty $key Hotkey_main_enabled -Value 1 -PropertyType DWord -Force | Out-Null
        New-ItemProperty $key Hotkey_main_mod -Value 0 -PropertyType DWord -Force | Out-Null
        New-ItemProperty $key Hotkey_main_vk -Value 122 -PropertyType DWord -Force | Out-Null
    }
    'XerahS' {
        $profile=Join-Path $directory 'XerahS/Settings'
        New-Item -ItemType Directory -Force $profile | Out-Null
        Copy-Item "$PSScriptRoot/configs/xerahs-ApplicationConfig.json" "$profile/ApplicationConfig.json" -Force
        Copy-Item "$PSScriptRoot/configs/xerahs-WorkflowsConfig.json" "$profile/WorkflowsConfig-$env:COMPUTERNAME.json" -Force
    }
    'PicPick' {
        @('[Setting]','ShowCaptureBar=0','CheckUpdate=0','CaptureShowNotification=0','[HotKeys3]','SelectCapture=11147') | Set-Content "$directory/picpick.ini"
    }
}
