fn main() {
    println!("cargo:rustc-link-arg-cdylib=/DELAYLOAD:fatality-probe-delayed.dll");
    println!("cargo:rustc-link-lib=delayimp");
}
