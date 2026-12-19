//! Desktop entry point. Android uses the JNI entry point exported by
//! `rune::android_main!` in the library instead.

fn main() {
    chummatag_mobile::start();
}
