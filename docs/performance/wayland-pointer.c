#include <assert.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>
#include "virtual-pointer.h"

static struct zwlr_virtual_pointer_manager_v1 *manager;
static struct wl_seat *seat;

static void global(void *data, struct wl_registry *registry, uint32_t name,
                   const char *interface, uint32_t version) {
    (void)data;
    (void)version;
    if (!strcmp(interface, "zwlr_virtual_pointer_manager_v1"))
        manager = wl_registry_bind(registry, name, &zwlr_virtual_pointer_manager_v1_interface, 1);
    else if (!strcmp(interface, "wl_seat"))
        seat = wl_registry_bind(registry, name, &wl_seat_interface, 1);
}

static void removed(void *data, struct wl_registry *registry, uint32_t name) {
    (void)data;
    (void)registry;
    (void)name;
}

static uint32_t milliseconds(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (uint32_t)(now.tv_sec * 1000 + now.tv_nsec / 1000000);
}

static void flush(struct wl_display *display, struct zwlr_virtual_pointer_v1 *pointer) {
    zwlr_virtual_pointer_v1_frame(pointer);
    assert(wl_display_roundtrip(display) >= 0);
    usleep(20000);
}

int main(int argc, char **argv) {
    assert(argc == 7);
    uint32_t x = strtoul(argv[1], NULL, 10), y = strtoul(argv[2], NULL, 10);
    uint32_t end_x = strtoul(argv[3], NULL, 10), end_y = strtoul(argv[4], NULL, 10);
    uint32_t width = strtoul(argv[5], NULL, 10), height = strtoul(argv[6], NULL, 10);
    assert(width && height && x < width && y < height && end_x < width && end_y < height);
    struct wl_display *display = wl_display_connect(NULL);
    assert(display);
    struct wl_registry *registry = wl_display_get_registry(display);
    const struct wl_registry_listener listener = {global, removed};
    wl_registry_add_listener(registry, &listener, NULL);
    assert(wl_display_roundtrip(display) >= 0 && manager && seat);
    struct zwlr_virtual_pointer_v1 *pointer = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, seat);
    assert(wl_display_roundtrip(display) >= 0);
    usleep(100000);
    zwlr_virtual_pointer_v1_motion_absolute(pointer, milliseconds(), x, y, width, height);
    flush(display, pointer);
    zwlr_virtual_pointer_v1_button(pointer, milliseconds(), 272, WL_POINTER_BUTTON_STATE_PRESSED);
    flush(display, pointer);
    for (int step = 1; step <= 20; step++) {
        uint32_t px = x + ((int64_t)end_x - x) * step / 20;
        uint32_t py = y + ((int64_t)end_y - y) * step / 20;
        zwlr_virtual_pointer_v1_motion_absolute(pointer, milliseconds(), px, py, width, height);
        flush(display, pointer);
    }
    zwlr_virtual_pointer_v1_button(pointer, milliseconds(), 272, WL_POINTER_BUTTON_STATE_RELEASED);
    flush(display, pointer);
    zwlr_virtual_pointer_v1_destroy(pointer);
    zwlr_virtual_pointer_manager_v1_destroy(manager);
    wl_seat_destroy(seat);
    wl_registry_destroy(registry);
    assert(wl_display_roundtrip(display) >= 0);
    wl_display_disconnect(display);
}
