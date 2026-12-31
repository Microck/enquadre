#define _WIN32_WINNT 0x0a00
#define COBJMACROS
#include <windows.h>
#include <dxgi1_2.h>
#include <shellscalingapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <wtsapi32.h>

struct active_monitor {
    MONITORINFOEXW info;
    DEVMODEW mode;
};

static unsigned int luid_high(LUID value) { return (unsigned int)value.HighPart; }

static BOOL fail(const wchar_t *message) { fwprintf(stderr, L"%ls (Win32 %lu)\n", message, GetLastError()); return FALSE; }

static BOOL CALLBACK monitor(HMONITOR handle, HDC dc, LPRECT rect, LPARAM context) {
    (void)dc; (void)rect;
    struct active_monitor *selected = (struct active_monitor *)context;
    MONITORINFOEXW info = {.cbSize = sizeof(info)};
    if (!GetMonitorInfoW(handle, (MONITORINFO *)&info)) return FALSE;
    DEVMODEW mode = {.dmSize = sizeof(mode)};
    if (!EnumDisplaySettingsW(info.szDevice, ENUM_CURRENT_SETTINGS, &mode)) return FALSE;
    if (selected) {
        if (!wcscmp(info.szDevice, selected->info.szDevice)) {
            selected->info = info;
            selected->mode = mode;
        }
    } else {
        const RECT r = info.rcMonitor;
        UINT x_dpi, y_dpi;
        if (FAILED(GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &x_dpi, &y_dpi))) return FALSE;
        wprintf(L"dpi\t%ls\t%u\t%u\n", info.szDevice, x_dpi, y_dpi);
        wprintf(L"monitor\t%ls\t%lu\t%ld,%ld,%ld,%ld\t%lux%lu\t%lu\t%lu\n",
                info.szDevice, info.dwFlags, r.left, r.top, r.right, r.bottom, mode.dmPelsWidth,
                mode.dmPelsHeight, mode.dmDisplayOrientation, mode.dmDisplayFrequency);
    }
    return TRUE;
}

static BOOL same_rect(RECT a, RECT b) {
    return a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom;
}

static BOOL enumerate_dxgi(MONITORINFOEXW monitor_info) {
    IDXGIFactory1 *factory;
    if (FAILED(CreateDXGIFactory1(&IID_IDXGIFactory1, (void **)&factory))) return fail(L"CreateDXGIFactory1 failed");
    UINT matches = 0;
    for (UINT a = 0;; a++) {
        IDXGIAdapter1 *adapter;
        if (IDXGIFactory1_EnumAdapters1(factory, a, &adapter) != S_OK) break;
        DXGI_ADAPTER_DESC1 adapter_desc;
        if (IDXGIAdapter1_GetDesc1(adapter, &adapter_desc) == S_OK) {
            for (UINT o = 0;; o++) {
                IDXGIOutput *output;
                if (IDXGIAdapter1_EnumOutputs(adapter, o, &output) != S_OK) break;
                DXGI_OUTPUT_DESC d;
                if (IDXGIOutput_GetDesc(output, &d) == S_OK) {
                    const RECT r = d.DesktopCoordinates;
                    wprintf(L"dxgi\t%08x:%08lx\t%u\t%ls\t%d\t%ld,%ld,%ld,%ld\t%d\t%ls\n",
                            luid_high(adapter_desc.AdapterLuid), adapter_desc.AdapterLuid.LowPart, o, d.DeviceName,
                            d.AttachedToDesktop, r.left, r.top, r.right, r.bottom, d.Rotation, adapter_desc.Description);
                    if (d.AttachedToDesktop && !wcscmp(d.DeviceName, monitor_info.szDevice) &&
                        same_rect(r, monitor_info.rcMonitor) &&
                        luid_high(adapter_desc.AdapterLuid) == luid_high(pinned_path.sourceInfo.adapterId) &&
                        adapter_desc.AdapterLuid.LowPart == pinned_path.sourceInfo.adapterId.LowPart &&
                        !wcscmp(pinned_target.monitorFriendlyDeviceName, L"HyperVMonitor") &&
                        !wcscmp(adapter_desc.Description, L"Microsoft Basic Render Driver")) {
                        wprintf(L"adapter\t%08x:%08lx\t%04x\t%04x\t%08x\t%u\t%u\t%ls\n",
                                luid_high(adapter_desc.AdapterLuid), adapter_desc.AdapterLuid.LowPart,
                                adapter_desc.VendorId, adapter_desc.DeviceId, adapter_desc.SubSysId,
                                adapter_desc.Revision, adapter_desc.Flags, adapter_desc.Description);
                        wprintf(L"selected-output\t%ls\t%08x:%08lx\t%u\t%ld,%ld,%ld,%ld\t%d\n",
                                d.DeviceName, luid_high(adapter_desc.AdapterLuid), adapter_desc.AdapterLuid.LowPart, o,
                                r.left, r.top, r.right, r.bottom, d.Rotation);
                        matches++;
                    }
                }
                IDXGIOutput_Release(output);
            }
        }
        IDXGIAdapter1_Release(adapter);
    }
    IDXGIFactory1_Release(factory);
    return matches == 1 || fail(L"Pinned display path must match exactly one attached DXGI output");
}

static BOOL enumerate_paths(void) {
    UINT32 path_count, mode_count;
    if (GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &path_count, &mode_count) != ERROR_SUCCESS)
        return fail(L"GetDisplayConfigBufferSizes failed");
    DISPLAYCONFIG_PATH_INFO *paths = calloc(path_count, sizeof(*paths));
    DISPLAYCONFIG_MODE_INFO *modes = calloc(mode_count, sizeof(*modes));
    DISPLAYCONFIG_PATH_INFO pinned_path = {0};
    DISPLAYCONFIG_TARGET_DEVICE_NAME pinned_target = {0};
    MONITORINFOEXW pinned_monitor = {0};
    UINT matches = 0;
    BOOL ok = FALSE;
    if (!paths || !modes || QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &path_count, paths, &mode_count, modes, NULL) != ERROR_SUCCESS)
        goto done;
    for (UINT32 i = 0; i < path_count; i++) {
        DISPLAYCONFIG_PATH_INFO p = paths[i];
        DISPLAYCONFIG_SOURCE_DEVICE_NAME source = {.header = {
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, sizeof(source), p.sourceInfo.adapterId, p.sourceInfo.id}};
        DISPLAYCONFIG_TARGET_DEVICE_NAME target = {.header = {
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, sizeof(target), p.targetInfo.adapterId, p.targetInfo.id}};
        if (DisplayConfigGetDeviceInfo(&source.header) != ERROR_SUCCESS ||
            DisplayConfigGetDeviceInfo(&target.header) != ERROR_SUCCESS || p.sourceInfo.modeInfoIdx >= mode_count || p.targetInfo.modeInfoIdx >= mode_count)
            goto done;
        if (modes[p.sourceInfo.modeInfoIdx].infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE ||
            modes[p.targetInfo.modeInfoIdx].infoType != DISPLAYCONFIG_MODE_INFO_TYPE_TARGET) goto done;
        DISPLAYCONFIG_SOURCE_MODE mode = modes[p.sourceInfo.modeInfoIdx].sourceMode;
        DISPLAYCONFIG_VIDEO_SIGNAL_INFO signal = modes[p.targetInfo.modeInfoIdx].targetMode.targetVideoSignalInfo;
        DISPLAYCONFIG_RATIONAL rate = p.targetInfo.refreshRate;
        wprintf(L"path\t%ls\t%ls\t%ls\t%08x:%08lx/%u\t%08x:%08lx/%u\t%ld,%ld\t%ux%u\t%d\t%u/%u\t%ux%u\t%u/%u\n",
                source.viewGdiDeviceName, target.monitorFriendlyDeviceName, target.monitorDevicePath,
                luid_high(p.sourceInfo.adapterId), p.sourceInfo.adapterId.LowPart, p.sourceInfo.id,
                luid_high(p.targetInfo.adapterId), p.targetInfo.adapterId.LowPart, p.targetInfo.id,
                mode.position.x, mode.position.y, mode.width, mode.height, p.targetInfo.rotation,
                rate.Numerator, rate.Denominator, signal.activeSize.cx, signal.activeSize.cy,
                signal.vSyncFreq.Numerator, signal.vSyncFreq.Denominator);
        if (path_count != 1 || p.targetInfo.rotation != DISPLAYCONFIG_ROTATION_IDENTITY ||
            !rate.Numerator || !rate.Denominator ||
            signal.activeSize.cx != mode.width || signal.activeSize.cy != mode.height) continue;

        matches++;
        struct active_monitor gdi = {0};
        wcscpy(gdi.info.szDevice, source.viewGdiDeviceName);
        if (!EnumDisplayMonitors(NULL, NULL, monitor, (LPARAM)&gdi) || !gdi.mode.dmSize) continue;
        RECT r = gdi.info.rcMonitor;
        if (!target.monitorDevicePath[0] || !p.targetInfo.targetAvailable ||
            mode.position.x != 0 || mode.position.y != 0 ||
            mode.position.x != r.left || mode.position.y != r.top ||
            r.right - r.left != mode.width || r.bottom - r.top != mode.height ||
            gdi.mode.dmPelsWidth != mode.width || gdi.mode.dmPelsHeight != mode.height ||
            !(gdi.info.dwFlags & MONITORINFOF_PRIMARY) || gdi.mode.dmDisplayOrientation != DMDO_DEFAULT) continue;

        pinned_monitor = gdi.info;
        pinned_target = target;
        pinned_path = p;
    }
    wprintf(L"mode-matches\t%u\n", matches);
    if (matches == 1 && pinned_monitor.szDevice[0]) {
        wprintf(L"monitor-pin\t%ls\t%ls\t%u\t%04x\t%04x\t%u\n", pinned_monitor.szDevice,
                pinned_target.monitorDevicePath, pinned_target.flags.edidIdsValid,
                pinned_target.edidManufactureId, pinned_target.edidProductCodeId, pinned_target.connectorInstance);
        ok = enumerate_dxgi(pinned_monitor);
    }
done:
    free(modes);
    free(paths);
    return ok || fail(L"Expected one active primary landscape display at the origin with an exact physical pin");
}

int wmain(void) {
    DWORD session;
    LPWSTR protocol;
    DWORD length;
    if (!ProcessIdToSessionId(GetCurrentProcessId(), &session) || session != WTSGetActiveConsoleSessionId() ||
        !WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, session, WTSClientProtocolType, &protocol, &length))
        return 2;
    BOOL local = length >= sizeof(USHORT) && *(USHORT *)protocol == 0;
    WTSFreeMemory(protocol);
    if (!local || GetSystemMetrics(SM_REMOTESESSION)) return 2;
    HDESK input = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    wchar_t current[128], thread[128];
    BOOL bound = input && GetUserObjectInformationW(input, UOI_NAME, current, sizeof(current), NULL) &&
        GetUserObjectInformationW(GetThreadDesktop(GetCurrentThreadId()), UOI_NAME, thread, sizeof(thread), NULL) &&
        !wcscmp(current, thread);
    if (input) CloseDesktop(input);
    if (!bound) return 3;
    wprintf(L"session\t%lu\t%ls\n", session, thread);
    if (!SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) ||
        !EnumDisplayMonitors(NULL, NULL, monitor, 0) || !enumerate_paths()) return 4;
    return 0;
}



