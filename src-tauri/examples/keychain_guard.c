// A keychain guard for `webview_probe --webcrypto`: loaded with
// DYLD_INSERT_LIBRARIES, it interposes the SecItem calls WebKit makes for
// its WebCrypto master key (account `com.apple.WebKit.WebCrypto.master+…`),
// counts and prints them, and answers them itself, so the real keychain is
// never read nor written (nor any prompt shown). It answers as a stale item
// from an earlier development build does: not found, then duplicate, which
// makes WebKit print the app's "Cannot store WebCrypto master key, error
// -25299". Every other keychain call passes through.
//
//   clang -dynamiclib -framework Security -framework CoreFoundation \
//     src-tauri/examples/keychain_guard.c -o target/keychain_guard.dylib
//
// Works on our own ad-hoc-signed binaries (no hardened runtime).

#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
#include <stdio.h>
#include <string.h>

int cs_keychain_guard_calls = 0;

static int is_webcrypto(CFDictionaryRef query) {
    if (!query) return 0;
    CFTypeRef account = CFDictionaryGetValue(query, kSecAttrAccount);
    if (!account || CFGetTypeID(account) != CFStringGetTypeID()) return 0;
    char buf[256];
    if (!CFStringGetCString(account, buf, sizeof buf, kCFStringEncodingUTF8)) return 0;
    return strncmp(buf, "com.apple.WebKit.WebCrypto.master", 33) == 0;
}

static OSStatus g_copy(CFDictionaryRef q, CFTypeRef *r) {
    if (is_webcrypto(q)) {
        cs_keychain_guard_calls++;
        fprintf(stderr, "keychain-guard: SecItemCopyMatching(WebCrypto master key) blocked\n");
        return errSecItemNotFound;
    }
    return SecItemCopyMatching(q, r);
}

static OSStatus g_add(CFDictionaryRef q, CFTypeRef *r) {
    if (is_webcrypto(q)) {
        cs_keychain_guard_calls++;
        fprintf(stderr, "keychain-guard: SecItemAdd(WebCrypto master key) blocked\n");
        return errSecDuplicateItem;
    }
    return SecItemAdd(q, r);
}

static OSStatus g_update(CFDictionaryRef q, CFDictionaryRef a) {
    if (is_webcrypto(q)) {
        cs_keychain_guard_calls++;
        fprintf(stderr, "keychain-guard: SecItemUpdate(WebCrypto master key) blocked\n");
        return errSecItemNotFound;
    }
    return SecItemUpdate(q, a);
}

static OSStatus g_delete(CFDictionaryRef q) {
    if (is_webcrypto(q)) {
        cs_keychain_guard_calls++;
        fprintf(stderr, "keychain-guard: SecItemDelete(WebCrypto master key) blocked\n");
        return errSecItemNotFound;
    }
    return SecItemDelete(q);
}

#define INTERPOSE(n, o) \
    __attribute__((used)) static struct { const void *r; const void *o; } \
    interpose_##o __attribute__((section("__DATA,__interpose"))) = {(const void *)n, (const void *)o}

INTERPOSE(g_copy, SecItemCopyMatching);
INTERPOSE(g_add, SecItemAdd);
INTERPOSE(g_update, SecItemUpdate);
INTERPOSE(g_delete, SecItemDelete);
