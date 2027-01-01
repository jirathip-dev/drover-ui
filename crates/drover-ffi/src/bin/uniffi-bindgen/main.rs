mod swift;

fn main() -> std::io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [action, file] = args.as_slice()
        && action == "wire"
    {
        return std::fs::write(file, swift::source());
    }
    uniffi::uniffi_bindgen_main();
    Ok(())
}
