//! Runs UniFFI's binding generator. Used in library mode on the built
//! `libxshare_ffi` (see `apps/mobile/modules/xshare-core/README.md`).

fn main() {
    uniffi::uniffi_bindgen_main()
}
