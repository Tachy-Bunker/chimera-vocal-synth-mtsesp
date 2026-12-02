// The MTS-ESP client (vendor/, 0BSD): the C++ that src/lib.rs calls. It loads libMTS at runtime, so
// nothing here links against it.
fn main() {
    println!("cargo:rerun-if-changed=vendor");
    cc::Build::new().cpp(true).file("vendor/libMTSClient.cpp").include("vendor").warnings(false).compile("mts_esp_client");
}
