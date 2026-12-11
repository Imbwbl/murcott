use anyhow::Result;

fn main() -> Result<()> {
    let mut config = prost_build::Config::new();
    config.type_attribute(".", "#[derive(serde::Serialize, serde::Deserialize)]");
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path()?);
    config.compile_protos(&["proto/music.proto"], &["proto/"])?;
    println!("cargo:rerun-if-changed=proto/music.proto");
    Ok(())
}
