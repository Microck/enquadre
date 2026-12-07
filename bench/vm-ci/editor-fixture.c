#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

static LRESULT CALLBACK draw(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_PAINT) {
        PAINTSTRUCT paint;
        HDC dc = BeginPaint(window, &paint);
        RECT bounds;
        GetClientRect(window, &bounds);
        for (int row = 0; row < 8; row++) {
            for (int col = 0; col < 12; col++) {
                RECT cell = {
                    bounds.right * col / 12, bounds.bottom * row / 8,
                    bounds.right * (col + 1) / 12, bounds.bottom * (row + 1) / 8
                };
                COLORREF color = ((row + col) & 1) ? RGB(56, 98, 152) : RGB(229, 235, 244);
                SetDCBrushColor(dc, color);
                FillRect(dc, &cell, GetStockObject(DC_BRUSH));
            }
        }
        EndPaint(window, &paint);
        return 0;
    }
    if (message == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, message, w, l);
}

int wmain(void) {
    if (!SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)) return 1;
    HINSTANCE instance = GetModuleHandleW(NULL);
    WNDCLASSW klass = {.lpfnWndProc = draw, .hInstance = instance, .lpszClassName = L"EnquadreEditorFixture"};
    if (!RegisterClassW(&klass)) return 2;
    int width = GetSystemMetrics(SM_CXSCREEN), height = GetSystemMetrics(SM_CYSCREEN);
    HWND window = CreateWindowExW(0, klass.lpszClassName, L"Enquadre benchmark image", WS_POPUP,
                                  0, 0, width, height, NULL, NULL, instance, NULL);
    if (!window) return 3;
    if (!SetWindowPos(window, HWND_TOP, 0, 0, width, height, SWP_SHOWWINDOW)) {
        DestroyWindow(window);
        return 4;
    }
    UpdateWindow(window);
    SetForegroundWindow(window);
    RECT bounds;
    if (!GetWindowRect(window, &bounds) || bounds.left != 0 || bounds.top != 0 ||
        bounds.right != width || bounds.bottom != height) {
        DestroyWindow(window);
        return 4;
    }
    RECT selection = {width * 3 / 10, height * 3 / 10, width * 6 / 10, height * 6 / 10};
    HWND above = GetTopWindow(NULL);
    for (; above && above != window; above = GetWindow(above, GW_HWNDNEXT)) {
        RECT next, overlap;
        if (IsWindowVisible(above) && !IsIconic(above) &&
            GetWindowRect(above, &next) && IntersectRect(&overlap, &selection, &next)) {
            DestroyWindow(window);
            return 5;
        }
    }
    if (!above) {
        DestroyWindow(window);
        return 5;
    }
    wprintf(L"%llu %d %d\n", (unsigned long long)(UINT_PTR)window, width, height);
    fflush(stdout);
    MSG message;
    while (GetMessageW(&message, NULL, 0, 0) > 0) DispatchMessageW(&message);
    return 0;
}
