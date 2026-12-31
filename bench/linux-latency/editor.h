// X11 capture overlays can omit _NET_WM_PID. XRes identifies the local client
// that created the window even when the window manager does not manage it.
#include <X11/extensions/XRes.h>
#include <X11/Xlib-xcb.h>

typedef struct {
    Window ids[256];
    double seen_ms[256];
    size_t count;
} WindowSet;

static int owner_pid(Display *d, Window win) {
    XResClientIdSpec spec = {win, XRES_CLIENT_ID_PID_MASK};
    XResClientIdValue *ids = NULL;
    long count = 0;
    int pid = -1;
    if (XResQueryClientIds(d, 1, &spec, &count, &ids) == Success) {
        for (long i = 0; i < count; i++)
            if (XResGetClientPid(&ids[i]) > 0) pid = XResGetClientPid(&ids[i]);
        XResClientIdsDestroy(count, ids);
    }
    return pid;
}

static int contains(const WindowSet *set, Window win) {
    for (size_t i = 0; i < set->count; i++) if (set->ids[i] == win) return 1;
    return 0;
}

static int title_matches(Display *d, Window w, const char *suffix) {
    if (!suffix) return 1;
    XTextProperty title;
    if (!XGetTextProperty(d, w, &title, XInternAtom(d, "_NET_WM_NAME", False)) || !title.value) return 0;
    size_t n = title.nitems, k = strlen(suffix);
    int matches = title.format == 8 && n >= k && !memcmp(title.value + n - k, suffix, k);
    XFree(title.value);
    return matches;
}

static void check_window_error(Display *d, int code) {
    if (code != BadWindow && code != BadDrawable) {
        char reason[256];
        XGetErrorText(d, code, reason, sizeof reason);
        fail(reason);
    }
}

static int eligible_tool_window(int map_state, int window_class, int width, int height) {
    return map_state == IsViewable && window_class != InputOnly && width >= 100 && height >= 100;
}

// A compositing WM can leave an iconified window mapped while keeping it off screen.
// Such a window must neither finish a reveal measurement nor enter its exclusion set.
static int compositor_hidden(Display *d, Window w) {
    Atom type;
    int format;
    unsigned long count, remaining;
    unsigned char *bytes = NULL;
    int status = XGetWindowProperty(d, w, XInternAtom(d, "_NET_WM_STATE", False),
        0, 0x1fffffff, False, XA_ATOM, &type, &format, &count, &remaining, &bytes);
    if (status != Success) return 1;
    Atom hidden = XInternAtom(d, "_NET_WM_STATE_HIDDEN", False);
    int found = 0;
    if (format == 32) for (unsigned long i = 0; i < count; i++)
        if (((Atom *)bytes)[i] == hidden) { found = 1; break; }
    if (bytes) XFree(bytes);
    return found;
}

static void window_query_error(Display *d, xcb_generic_error_t *error) {
    if (!error) return;
    check_window_error(d, error->error_code);
    free(error);
}

// Batch each level's geometry queries so unrelated windows cannot turn the
// nominal 1 ms polling interval into a long series of server round trips.
// Replies are still inspected front-to-back, with the original eligibility checks.
static void tool_windows(Display *d, Window parent, const char *names, WindowSet *found, int large, const char *title_suffix) {
    Window root, up, *children = NULL;
    unsigned count = 0;
    if (!XQueryTree(d, parent, &root, &up, &children, &count)) return;
    if (!count) { if (children) XFree(children); return; }
    struct Queries {
        xcb_get_window_attributes_cookie_t attributes;
        xcb_get_geometry_cookie_t geometry;
    } *queries = calloc(count, sizeof *queries);
    if (!queries) fail("cannot allocate window queries");
    // Xlib retains event ownership; XCB only batches requests on the same connection.
    xcb_connection_t *connection = XGetXCBConnection(d);
    for (unsigned i = count; i > 0; i--) {
        queries[i - 1].attributes = xcb_get_window_attributes(connection, children[i - 1]);
        queries[i - 1].geometry = xcb_get_geometry(connection, children[i - 1]);
    }
    xcb_flush(connection);
    while (count) {
        Window w = children[--count];
        xcb_generic_error_t *attribute_error = NULL, *geometry_error = NULL;
        xcb_get_window_attributes_reply_t *attributes = xcb_get_window_attributes_reply(connection, queries[count].attributes, &attribute_error);
        xcb_get_geometry_reply_t *geometry = xcb_get_geometry_reply(connection, queries[count].geometry, &geometry_error);
        window_query_error(d, attribute_error);
        window_query_error(d, geometry_error);
        int eligible = attributes && geometry && eligible_tool_window(
            attributes->map_state, attributes->_class, geometry->width, geometry->height);
        free(attributes);
        free(geometry);
        if (!eligible) continue;
        if (is_tool(owner_pid(d, w), names)) {
            // A candidate may have changed since its batched reply. Validate its
            // current visibility and size before accepting the observation.
            XWindowAttributes current;
            if (!XGetWindowAttributes(d, w, &current) ||
                !eligible_tool_window(current.map_state, current.class, current.width, current.height)) continue;
            if (compositor_hidden(d, w)) continue;
            if (large && (long)current.width * current.height < (long)W * H / 2) continue;
            if (!title_matches(d, w, title_suffix)) continue;
            if (found->count == 256) fail("too many tool windows");
            // Timestamp this candidate before scanning unrelated branches.
            found->seen_ms[found->count] = now_ms();
            found->ids[found->count++] = w;
        } else {
            tool_windows(d, w, names, found, large, title_suffix);
        }
    }
    free(queries);
    XFree(children);
}

static Window new_window(Display *d, Window root, const char *names, const WindowSet *old, int capture, const char *title_suffix, double *seen) {
    double deadline = now_ms() + (capture ? 5000 : 10000);
    do {
        WindowSet visible = {0};
        tool_windows(d, root, names, &visible, capture, title_suffix);
        for (size_t i = 0; i < visible.count; i++) {
            Window w = visible.ids[i];
            if (contains(old, w)) continue;
            if (seen) *seen = visible.seen_ms[i];
            return w;
        }
        sleep_ms(1);
    } while (now_ms() < deadline);
    return None;
}

static int viewable(Display *d, Window win) {
    XWindowAttributes a;
    return XGetWindowAttributes(d, win, &a) && a.map_state == IsViewable;
}

static Window root_frame(Display *d, Window root, Window client) {
    Window frame = client, parent, tree_root, *children;
    unsigned count;
    while (XQueryTree(d, frame, &tree_root, &parent, &children, &count)) {
        if (children) XFree(children);
        if (parent == root) return frame;
        if (!parent) break;
        frame = parent;
    }
    return None;
}

static unsigned long marker_color(unsigned run) {
    return (0x8340d0u + 0x030000u * run) & 0xffffffu;
}

// The drag spans 30-60% of the screen. Put three broad bands across that crop
// so a scaled preview still has solid pixels away from the band boundaries.
static void paint_marker(Display *d, Window pattern, unsigned long colors[3]) {
    GC gc = XCreateGC(d, pattern, 0, NULL);
    for (int i = 0; i < 3; i++) {
        XSetForeground(d, gc, colors[i]);
        XFillRectangle(d, pattern, gc, 0, H * (3+i) / 10, W, H * (4+i) / 10 - H * (3+i) / 10);
    }
    XFreeGC(d, gc);
}

static double marker_visible(Display *d, Window root, Window editor, const unsigned long colors[3]) {
    XWindowAttributes a;
    Window child;
    int x, y;
    if (!XGetWindowAttributes(d, editor, &a) || a.map_state != IsViewable ||
        !XTranslateCoordinates(d, editor, root, a.width / 2, 0, &x, &y, &child)) return 0;
    int top = y > 0 ? y : 0;
    int end = y + a.height < H ? y + a.height : H;
    if (x < 0 || x >= W || top >= end) return 0;
    XImage *strip = XGetImage(d, root, x, top, 1, end - top, AllPlanes, ZPixmap);
    double observed = now_ms();
    if (!strip) fail("cannot read editor pixels");
    int band = 0, length = 0, middle = 0;
    for (int row = 0; row < strip->height && band < 3; row++) {
        if ((XGetPixel(strip, 0, row) & 0xffffff) != colors[band]) {
            length = 0;
            continue;
        }
        if (++length == 16) {
            if (band == 1) middle = top + row;
            band++;
            length = 0;
        }
    }
    XDestroyImage(strip);
    // A mapped editor can still be behind an overlay or a preview.
    int dx, dy;
    if (band != 3 || !XTranslateCoordinates(d, root, root, x, middle, &dx, &dy, &child) ||
        child == None || child != root_frame(d, root, editor) || compositor_hidden(d, editor)) return 0;
    return observed;
}

static int transient_window_error(Display *d, XErrorEvent *e) {
    check_window_error(d, e->error_code);
    return 0;
}

static int editor_cmd(int argc, char **argv) {
    const char *names = opt(argc, argv, "procs", NULL);
    const char *keys = opt(argc, argv, "keys", NULL);
    const char *command = opt(argc, argv, "run", NULL);
    const char *action = opt(argc, argv, "action", "release");
    if (!names || (!keys && !command)) fail("editor requires --procs and --keys or --run");
    Display *d = XOpenDisplay(NULL);
    if (!d || ScreenCount(d) != 1) fail("editor needs one X screen");
    XSetErrorHandler(transient_window_error);
    Window root = DefaultRootWindow(d);
    W = DisplayWidth(d, DefaultScreen(d)); H = DisplayHeight(d, DefaultScreen(d));
    XSetWindowAttributes attrs = {.background_pixel=0x808080};
    Window pattern = XCreateWindow(d, root, 0, 0, W, H, 0, CopyFromParent, InputOutput,
        CopyFromParent, CWBackPixel, &attrs);
    Atom fullscreen = XInternAtom(d, "_NET_WM_STATE_FULLSCREEN", False);
    XChangeProperty(d, pattern, XInternAtom(d, "_NET_WM_STATE", False), XA_ATOM, 32, PropModeReplace, (unsigned char *)&fullscreen, 1);
    XStoreName(d, pattern, "linux-latency editor pattern");
    for (int run = 0; run < atoi(opt(argc, argv, "runs", "11")); run++) {
        XMapRaised(d, pattern);
        XEvent activate = {.xclient = {.type=ClientMessage, .display=d, .window=pattern,
            .message_type=XInternAtom(d, "_NET_ACTIVE_WINDOW", False), .format=32}};
        activate.xclient.data.l[0] = 2;
        XSendEvent(d, root, False, SubstructureRedirectMask | SubstructureNotifyMask, &activate);
        XSync(d, False); sleep_ms(300);
        Window tree_root, parent, *children = NULL;
        unsigned count = 0;
        if (!XQueryTree(d, root, &tree_root, &parent, &children, &count)) fail("no window stack");
        Window frame = root_frame(d, root, pattern);
        int left, top;
        Window child;
        XWindowAttributes dimensions;
        if (!XGetWindowAttributes(d, pattern, &dimensions) || !XTranslateCoordinates(d, pattern, root, 0, 0, &left, &top, &child) ||
            left != 0 || top != 0 || dimensions.width != W || dimensions.height != H) fail("pattern does not fill screen");
        while (count && children[count-1] != frame) {
            XWindowAttributes a;
            // Cinnamon draws tray icons as small override-redirect windows above everything. A 24 px
            // icon in a corner hides nothing the editor timing reads, so only larger windows count.
            if (XGetWindowAttributes(d, children[--count], &a) && a.map_state == IsViewable && a.class != InputOnly &&
                !(a.override_redirect && a.width * a.height <= 64 * 64) &&
                a.x < W && a.y < H && a.x + a.width > 0 && a.y + a.height > 0) {
                // Name the covering window: the usual culprits are a tool's leftover window or a
                // desktop notification, and the fix differs for each.
                char *name = NULL;
                XFetchName(d, children[count], &name);
                fprintf(stderr, "covering window 0x%lx \"%s\" %dx%d+%d+%d override=%d\n", children[count],
                    name ? name : "", a.width, a.height, a.x, a.y, a.override_redirect);
                fail("pattern is covered");
            }
        }
        XFree(children);
        if (!count) fail("pattern is missing");
        unsigned long colors[] = {0x32ba75, marker_color(run), 0xea7231};
        paint_marker(d, pattern, colors);
        WindowSet old = {0};
        tool_windows(d, root, names, &old, 0, NULL);
        if (command) {
            pid_t child = fork();
            if (child < 0) fail("cannot start tool");
            if (child == 0) { execl("/bin/sh", "sh", "-c", command, (char *)NULL); _exit(127); }
        } else press(d, keys);
        Window capture = new_window(d, root, names, &old, 1, NULL, NULL);
        if (!capture) fail("no new capture window");
        XClearWindow(d, pattern);
        XFlush(d);
        sleep_ms(500);
        for (int i = 0; i <= 10; i++) {
            int x = W * (30 + 3*i) / 100, y = H * (30 + 3*i) / 100, dx, dy;
            Window at = root, child;
            while (at != capture && XTranslateCoordinates(d, root, at, x, y, &dx, &dy, &child) && child)
                at = child;
            if (at != capture) {
                if (i) { XTestFakeButtonEvent(d, 1, False, CurrentTime); XSync(d, False); }
                fail("capture is not under the drag");
            }
            XTestFakeMotionEvent(d, DefaultScreen(d), x, y, CurrentTime);
            if (!i) XTestFakeButtonEvent(d, 1, True, CurrentTime);
            XFlush(d); sleep_ms(15);
        }
        tool_windows(d, root, names, &old, 0, NULL);
        double asked = now_ms();
        XTestFakeButtonEvent(d, 1, False, CurrentTime); XFlush(d);
        int overlay = !strcmp(action, "overlay");
        if (!strncmp(action, "preview:", 8)) {
            const char *confirm = opt(argc, argv, "confirm", NULL);
            if (confirm) {
                sleep_ms(200);
                if (!viewable(d, capture)) fail("selection closed before confirmation");
                press(d, confirm);
            }
            double deadline = now_ms() + 5000;
            while (viewable(d, capture) && now_ms() < deadline) sleep_ms(10);
            if (viewable(d, capture)) fail("selection confirmation did not close capture");
            // Shutter opens successive captures in the same preview window.
            WindowSet none = {0};
            Window preview = new_window(d, root, names, &none, 0, opt(argc, argv, "preview-title-suffix", NULL), NULL);
            if (!preview) fail("no capture preview");
            sleep_ms(400);
            Window focus;
            int revert;
            XSetInputFocus(d, preview, RevertToPointerRoot, CurrentTime);
            XGetInputFocus(d, &focus, &revert);
            if (focus <= PointerRoot || !is_tool(owner_pid(d, focus), names)) fail("preview lacks focus");
            tool_windows(d, root, names, &old, 0, NULL);
            asked = press(d, action + 8);
        } else if (!overlay && strcmp(action, "release")) {
            sleep_ms(400);
            char *steps = strdup(action), *save;
            for (char *s = strtok_r(steps, ",", &save); s; s = strtok_r(NULL, ",", &save)) {
                if (!viewable(d, capture)) fail("capture closed before editor action");
                asked = press(d, s);
                if (*save) sleep_ms(150);
            }
            free(steps);
        }
        Window editor = overlay ? capture : new_window(d, root, names, &old, 0, opt(argc, argv, "editor-title-suffix", NULL), NULL);
        if (!editor) fail("no editor window");
        double displayed = now_ms();
        if (!overlay) {
            // Re-read after the ownership check. A disappearing preview could
            // otherwise supply the pixels just before the editor takes focus.
            double deadline = asked + 10000;
            do {
                displayed = marker_visible(d, root, editor, colors);
                if (displayed) displayed = marker_visible(d, root, editor, colors);
                if (now_ms() >= deadline) fail("current screenshot missing from editor");
                if (!displayed) sleep_ms(1);
            } while (!displayed);
        }
        const char *method = overlay ? "overlay" : "pixels";
        double settle = 3000 - (now_ms() - displayed);
        if (settle > 0) sleep_ms(settle);
        if (!viewable(d, editor)) fail("editing window disappeared");
        int processes;
        double editing_mb = tool_memory(names, &processes) / 1024.;
        if (!processes) fail("cannot read editing memory");
        if (overlay) press(d, "esc");
        else {
            XClientMessageEvent close_event = {.type=ClientMessage, .display=d, .window=editor,
                .message_type=XInternAtom(d, "WM_PROTOCOLS", False), .format=32};
            close_event.data.l[0] = XInternAtom(d, "WM_DELETE_WINDOW", False);
            XSendEvent(d, editor, False, NoEventMask, (XEvent *)&close_event); XFlush(d);
        }
        double deadline = now_ms() + 5000;
        while (viewable(d, editor) && now_ms() < deadline) sleep_ms(10);
        if (viewable(d, editor)) fail("editing window still open");
        sleep_ms(3000);
        char latency[32] = "null";
        if (!overlay) snprintf(latency, sizeof latency, "%.1f", displayed - asked);
        emit("{\"run\":%d,\"ms\":%s,\"how\":\"%s\",\"editor_mb\":%.1f,\"after_mb\":%.1f,\"closed\":true}",
            run, latency, method, editing_mb, tool_memory(names, &processes) / 1024.);
        while (waitpid(-1, NULL, WNOHANG) > 0) {}
    }
    XCloseDisplay(d);
    return 0;
}
