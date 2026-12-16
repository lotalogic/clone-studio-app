/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! The page view's WebCrypto master key, supplied by the app so that WebKit
//! never reaches for the keychain (macOS).
//!
//! When a page stores a `CryptoKey` (IndexedDB, `postMessage` to a worker…),
//! WebKit wraps it with a 16-byte master key obtained in the UI process
//! (`WebPageProxy::getWebCryptoMasterKey`, WebKit main, read 2026-11-26):
//! first from the website data store's client, then from the navigation
//! delegate's private `_webCryptoMasterKeyForWebView:`, else from the login
//! keychain (`WebCore::defaultWebCryptoMasterKey`, an item named
//! `com.apple.WebKit.WebCrypto.master+<app>`), even for a non-persistent
//! store. A development binary is re-signed ad hoc at every build, so the
//! item an earlier build created is not readable without a prompt, cannot be
//! created again (`Cannot store WebCrypto master key, error -25299`), and
//! the page gets no key: WhatsApp Web never showed its QR code
//! (2026-11-26).
//!
//! The page view's data store is its own (incognito: a new
//! `nonPersistentDataStore` per view, wry 0.57.3), so its client is ours to
//! set: an object answering the private `_WKWebsiteDataStoreDelegate`
//! method `webCryptoMasterKey:` (macOS 15+) with a random key made for that
//! store. Nothing the store holds outlives it, so the key need not either;
//! it is never logged nor written. The app's own webview keeps WebKit's
//! defaults (its store is not touched), and wry's delegates are not touched.
//! A kept site session (`page.rs`, opt-in per site) needs the same key
//! across launches: [`attach_key`] takes it, kept under the app data
//! directory (0600), never the keychain.
//!
//! Shared with `examples/webview_probe.rs` (`--webcrypto`), which proves it.

use std::ffi::c_void;

use block2::Block;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_foundation::NSData;

/// WebKit's master key size (`masterKeySizeInBytes`, wrapped with AES key
/// wrap).
pub const KEY_BYTES: usize = 16;

unsafe extern "C" {
    // libSystem: the kernel's CSPRNG, never fails.
    fn arc4random_buf(buf: *mut c_void, nbytes: usize);
    fn objc_setAssociatedObject(
        object: *mut AnyObject,
        key: *const c_void,
        value: *mut AnyObject,
        policy: usize,
    );
}

/// `OBJC_ASSOCIATION_RETAIN_NONATOMIC`.
const RETAIN_NONATOMIC: usize = 1;
/// The association's key: only its address matters.
static ASSOCIATION: u8 = 0;

pub struct Ivars {
    key: Retained<NSData>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the class adds no
    // Drop and only reads its immutable ivar.
    #[unsafe(super(NSObject))]
    #[name = "CloneStudioPageWebCryptoKey"]
    #[ivars = Ivars]
    pub struct PageKey;

    impl PageKey {
        /// `_WKWebsiteDataStoreDelegate`'s `webCryptoMasterKey:`.
        #[unsafe(method(webCryptoMasterKey:))]
        fn web_crypto_master_key(&self, done: &Block<dyn Fn(*mut NSData)>) {
            done.call((Retained::as_ptr(&self.ivars().key).cast_mut(),));
        }
    }
);

impl PageKey {
    fn new(given: Option<[u8; KEY_BYTES]>) -> Retained<Self> {
        let mut bytes = given.unwrap_or_else(|| {
            let mut b = [0u8; KEY_BYTES];
            // SAFETY: a valid buffer of that length.
            unsafe { arc4random_buf(b.as_mut_ptr().cast(), KEY_BYTES) };
            b
        });
        let key = NSData::with_bytes(&bytes);
        bytes.fill(0);
        let this = Self::alloc().set_ivars(Ivars { key });
        // SAFETY: NSObject's designated initialiser.
        unsafe { msg_send![super(this), init] }
    }
}

/// Gives the WKWebView's data store a master key of its own: `key`, a kept
/// site session's stable key (its stored CryptoKeys are readable again at
/// the next launch), or `None`: a random one. False when this WebKit has no
/// such hook (WebKit then falls back to the keychain, as before).
///
/// # Safety
///
/// `webview` is a live `WKWebView`, and this runs on the main thread.
pub unsafe fn attach_key(webview: *mut c_void, key: Option<[u8; KEY_BYTES]>) -> bool {
    if webview.is_null() {
        return false;
    }
    // SAFETY: the caller's contract; both getters exist on every WKWebView
    // and WKWebViewConfiguration and return autoreleased objects.
    unsafe {
        let view: &AnyObject = &*webview.cast::<AnyObject>();
        let config: *mut AnyObject = msg_send![view, configuration];
        if config.is_null() {
            return false;
        }
        let store: *mut AnyObject = msg_send![&*config, websiteDataStore];
        if store.is_null() {
            return false;
        }
        let store: &AnyObject = &*store;
        let responds: bool = msg_send![store, respondsToSelector: sel!(set_delegate:)];
        if !responds {
            return false;
        }
        let key = PageKey::new(key);
        // The store keeps its delegate weakly; a delegate gone would send
        // WebKit back to the keychain. The store owns it instead (no cycle:
        // the delegate holds no reference back).
        objc_setAssociatedObject(
            (store as *const AnyObject).cast_mut(),
            (&raw const ASSOCIATION).cast(),
            Retained::as_ptr(&key).cast::<AnyObject>().cast_mut(),
            RETAIN_NONATOMIC,
        );
        let _: () = msg_send![store, set_delegate: &*key];
        true
    }
}
