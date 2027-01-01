// Smoke-test the same dynamic lookup and client ABI as the Rust player.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(void) {
    void *lib = dlopen("libmpv.so.2", RTLD_NOW | RTLD_LOCAL);
    if (!lib) {
        fprintf(stderr, "%s\n", dlerror());
        return 1;
    }
    unsigned long (*version)(void) = dlsym(lib, "mpv_client_api_version");
    void *(*create)(void) = dlsym(lib, "mpv_create");
    int (*initialize)(void *) = dlsym(lib, "mpv_initialize");
    void (*destroy)(void *) = dlsym(lib, "mpv_terminate_destroy");
    Dl_info info;
    if (!version || !create || !initialize || !destroy || !dladdr(version, &info)
        || !strstr(info.dli_fname, "/RocketViewer/lib/libmpv.so.2")
        || !dlsym(lib, "mpv_render_context_create") || version() >> 16 != 2)
        return 1;
    void *client = create();
    if (!client || initialize(client) < 0)
        return 1;
    printf("Initialized %s, client API %lu.%lu\n", info.dli_fname, version() >> 16, version() & 65535);
    destroy(client);
    return 0;
}
