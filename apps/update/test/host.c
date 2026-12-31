// Exercise the public ABI twice without creating a window or unloading the DLL.
#include <assert.h>
#include <stdint.h>
#include <stdlib.h>
#include <windows.h>

static intptr_t request(uint64_t token, uint32_t op, const void *s, size_t len, void *out, size_t cap) {
    // No LIST or DPI query is needed for an ordinary headless start.
    abort();
}

static BOOL CALLBACK no_window(HWND window, LPARAM unused) {
    DWORD pid;
    GetWindowThreadProcessId(window, &pid);
    return pid != GetCurrentProcessId();
}

int main(void) {
    HMODULE dll = LoadLibraryW(L"plugins/sample/app/plughelm_update.dll");
    assert(dll);
    int32_t (*entry)(uint32_t, const void *, size_t) = (void *)GetProcAddress(dll, "plughelm_v1");
    assert(entry);
    struct { uint64_t token; __typeof__(&request) call; } context = {1, request};
    const char path[] = "plugins/sample/data";
    assert(entry(1, path, sizeof(path)-1) != 0);
    assert(entry(4, NULL, sizeof(context)) != 0);
    assert(entry(4, &context, sizeof(context)-1) != 0);
    assert(entry(4, &context, sizeof(context)) == 0);
    assert(entry(1, "/", 1) != 0);
    for (; context.token <= 2; ++context.token) {
        assert(entry(4, &context, sizeof(context)) == 0);
        assert(entry(4, &context, sizeof(context)) != 0);
        assert(entry(1, path, sizeof(path)-1) == 0);
        assert(entry(1, path, sizeof(path)-1) != 0);
        const unsigned char invalid = 255;
        assert(entry(2, &invalid, 1) != 0);
        assert(entry(2, "unknown", 7) != 0);
        assert(EnumWindows(no_window, 0));
        assert(entry(3, NULL, 0) == 0);
        assert(entry(2, "settings", 8) != 0);
    }
    FreeLibrary(dll);
}
