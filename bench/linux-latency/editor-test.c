// Run on an isolated X server: xvfb-run -a ./editor-test
#define main observer_main
#include "linux-latency.c"
#undef main
#include <assert.h>
#include <sys/prctl.h>

// Exercise batched discovery through a non-tool frame, including a toolbar that grows.
static void batching_semantics(Display *d) {
    Window root = DefaultRootWindow(d);
    Window frame = XCreateSimpleWindow(d, root, 0, 0, 300, 200, 0, 0, 0);
    XMapWindow(d, frame);
    XSync(d, False);
    int ready[2], stop[2];
    assert(pipe(ready) == 0 && pipe(stop) == 0);
    pid_t child = fork();
    assert(child >= 0);
    if (child == 0) {
        close(ConnectionNumber(d));
        close(ready[0]);
        close(stop[1]);
        assert(prctl(PR_SET_NAME, "batch-proof") == 0);
        Display *fixture = XOpenDisplay(NULL);
        assert(fixture);
        Window windows[5];
        windows[0] = XCreateSimpleWindow(fixture, frame, 0, 0, 300, 200, 0, 0, 0);
        windows[1] = XCreateSimpleWindow(fixture, root, 0, 0, W, H, 0, 0, 0);
        windows[2] = XCreateWindow(fixture, root, 0, 0, 300, 200, 0, 0,
            InputOnly, CopyFromParent, 0, NULL);
        windows[3] = XCreateSimpleWindow(fixture, root, 0, 0, W, H, 0, 0, 0);
        windows[4] = XCreateSimpleWindow(fixture, root, 0, 0, 300, 55, 0, 0, 0);
        for (int i = 0; i < 5; i++) {
            const char *title = i == 0 ? "fixture - nested" : i == 4 ? "fixture - toolbar" : "fixture - other";
            XChangeProperty(fixture, windows[i], XInternAtom(fixture, "_NET_WM_NAME", False),
                XInternAtom(fixture, "UTF8_STRING", False), 8, PropModeReplace,
                (const unsigned char *)title, strlen(title));
            if (i != 3) XMapWindow(fixture, windows[i]);
        }
        Window widget = XCreateSimpleWindow(fixture, windows[1], 0, 0, 300, 200, 0, 0, 0);
        XMapWindow(fixture, widget);
        XSync(fixture, False);
        assert(write(ready[1], windows, sizeof windows) == sizeof windows);
        char done;
        assert(read(stop[0], &done, 1) == 1);
        XCloseDisplay(fixture);
        _exit(0);
    }
    close(ready[1]);
    close(stop[0]);
    Window windows[5];
    assert(read(ready[0], windows, sizeof windows) == sizeof windows);
    WindowSet visible = {0};
    tool_windows(d, root, "batch-proof", &visible, 0, NULL);
    assert(visible.count == 2 && visible.ids[0] == windows[1] && visible.ids[1] == windows[0]);
    WindowSet large = {0};
    tool_windows(d, root, "batch-proof", &large, 1, NULL);
    assert(large.count == 1 && large.ids[0] == windows[1]);
    WindowSet titled = {0};
    tool_windows(d, root, "batch-proof", &titled, 0, " - nested");
    assert(titled.count == 1 && titled.ids[0] == windows[0]);
    XResizeWindow(d, windows[4], 300, 200);
    XSync(d, False);
    assert(new_window(d, root, "batch-proof", &visible, 0, " - toolbar", NULL) == windows[4]);
    XResizeWindow(d, windows[4], 300, 55);
    XMapWindow(d, windows[3]);
    XSync(d, False);
    assert(new_window(d, root, "batch-proof", &visible, 1, NULL, NULL) == windows[3]);
    Atom state = XInternAtom(d, "_NET_WM_STATE", False);
    Atom hidden = XInternAtom(d, "_NET_WM_STATE_HIDDEN", False);
    XChangeProperty(d, windows[3], state, XA_ATOM, 32, PropModeReplace, (unsigned char *)&hidden, 1);
    XSync(d, False);
    WindowSet before_reveal = {0};
    tool_windows(d, root, "batch-proof", &before_reveal, 0, NULL);
    assert(!contains(&before_reveal, windows[3]));
    assert(viewable(d, windows[3])); // The real mapped window distinguishes X visibility from WM visibility.
    XDeleteProperty(d, windows[3], state);
    XSync(d, False);
    assert(new_window(d, root, "batch-proof", &before_reveal, 1, NULL, NULL) == windows[3]);
    assert(write(stop[1], "x", 1) == 1);
    int status;
    assert(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    close(ready[0]);
    close(stop[1]);
    XDestroyWindow(d, frame);
    XSync(d, False);
    puts("managed frames, InputOnly, child widgets, area, title, resize and map transitions verified");
}

int main(void) {
    Display *d = XOpenDisplay(NULL);
    assert(d);
    W = DisplayWidth(d, DefaultScreen(d));
    H = DisplayHeight(d, DefaultScreen(d));
    Window root = DefaultRootWindow(d);
    Window target = XCreateSimpleWindow(d, root, 0, 0, W, H, 0, 0, 0);
    XMapWindow(d, target);
    unsigned long colors[] = {0x32ba75, marker_color(41), 0xea7231};
    assert(!marker_visible(d, root, target, colors));
    paint_marker(d, target, colors);
    assert(marker_visible(d, root, target, colors));
    colors[1] = marker_color(42);
    assert(!marker_visible(d, root, target, colors));
    paint_marker(d, target, colors);
    assert(marker_visible(d, root, target, colors));
    Window cover = XCreateSimpleWindow(d, root, 0, 0, W, H, 0, 0, 0);
    XMapWindow(d, cover);
    paint_marker(d, cover, colors);
    assert(!marker_visible(d, root, target, colors));
    XDestroyWindow(d, cover);
    XDestroyWindow(d, target);
    // These real windows sit below the target, making the remainder of the scan measurable.
    for (int i = 0; i < 256; i++) {
        Window w = XCreateSimpleWindow(d, root, 0, 0, 20, 20, 0, 0, 0);
        XMapWindow(d, w);
    }
    XSync(d, False);
    int ready[2], stop[2];
    assert(pipe(ready) == 0 && pipe(stop) == 0);
    pid_t child = fork();
    assert(child >= 0);
    if (child == 0) {
        close(ConnectionNumber(d));
        close(ready[0]);
        close(stop[1]);
        assert(prctl(PR_SET_NAME, "observer-proof") == 0);
        Display *fixture = XOpenDisplay(NULL);
        assert(fixture);
        Window windows[4];
        for (int i = 0; i < 4; i++) {
            int width = i == 3 ? 20 : 300;
            windows[i] = XCreateSimpleWindow(fixture, DefaultRootWindow(fixture),
                0, 0, width, 200, 0, 0, 0);
            const char *title = i == 0 ? "fixture - wanted" : "fixture - other";
            XChangeProperty(fixture, windows[i], XInternAtom(fixture, "_NET_WM_NAME", False),
                XInternAtom(fixture, "UTF8_STRING", False), 8, PropModeReplace,
                (const unsigned char *)title, strlen(title));
            if (i != 2) XMapWindow(fixture, windows[i]);
        }
        XSync(fixture, False);
        assert(write(ready[1], windows, sizeof windows) == sizeof windows);
        char done;
        assert(read(stop[0], &done, 1) == 1);
        XCloseDisplay(fixture);
        _exit(0);
    }
    close(ready[1]);
    close(stop[0]);
    Window windows[4];
    assert(read(ready[0], windows, sizeof windows) == sizeof windows);
    WindowSet visible = {0};
    tool_windows(d, root, "observer-proof", &visible, 0, NULL);
    assert(visible.count == 2);
    assert(visible.ids[0] == windows[1] && visible.ids[1] == windows[0]);
    assert(visible.seen_ms[0] <= visible.seen_ms[1]);
    WindowSet old = {0};
    double before = now_ms(), seen = 0;
    Window found = new_window(d, root, "observer-proof", &old, 0, " - wanted", &seen);
    double finished = now_ms();
    assert(found == windows[0]);
    assert(before <= seen && seen < finished);
    // Excluding an existing window must still find the next eligible one.
    old.ids[old.count++] = windows[1];
    assert(new_window(d, root, "observer-proof", &old, 0, NULL, NULL) == windows[0]);
    printf("target and title verified; hidden/small windows excluded; trailing scan %.3f ms\n",
        finished - seen);
    assert(write(stop[1], "x", 1) == 1);
    int status;
    assert(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    batching_semantics(d);
    XCloseDisplay(d);
    return 0;
}
