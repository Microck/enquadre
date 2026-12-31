#include <X11/Xlib.h>
#include <stdio.h>
#include <time.h>
int main(void) {
    Display *d=XOpenDisplay(NULL);
    XSelectInput(d,DefaultRootWindow(d),SubstructureNotifyMask);
    for (;;) {
        XEvent e; XNextEvent(d,&e);
        struct timespec t; clock_gettime(CLOCK_MONOTONIC,&t);
        if (e.type!=MapNotify && e.type!=UnmapNotify && e.type!=ReparentNotify) continue;
        fprintf(stderr,"event %.3f %s %lx\n", t.tv_sec*1000.+t.tv_nsec/1e6,
            e.type==MapNotify?"map":e.type==UnmapNotify?"unmap":"reparent",e.xmap.window);
    }
}
