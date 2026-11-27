//! Tells the dictee binaries where to find the sherpa-onnx shared libraries (Parakeet engine) at run time.

fn main() {
    // `$ORIGIN` is the folder of the running binary:
    // - `$ORIGIN`: `target/<profile>/`, where the sherpa-onnx build puts the libraries (development),
    // - `$ORIGIN/..`: the same folder, seen from the test binaries in `target/<profile>/deps/`,
    // - `$ORIGIN/../lib/dictee`: the installed layout (`~/.local/bin/dictee` + `~/.local/lib/dictee/*.so`, see install.sh).
    for dir in ["$ORIGIN", "$ORIGIN/..", "$ORIGIN/../lib/dictee"] {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
