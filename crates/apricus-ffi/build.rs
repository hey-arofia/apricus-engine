fn main() {
    cxx_build::bridge("src/lib.rs")
        .std("c++20")
        .compile("apricus-ffi-bridge");

    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=src/viewport.rs");
}
