fn main() -> Result<(), Box<dyn std::error::Error>> {
    giong_grpc_build::compile(&["proto/inventory.proto"], &["proto"])?;
    Ok(())
}
