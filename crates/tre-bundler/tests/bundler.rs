use tre_bundler::{bundle_routes, BundleOptions, CompiledRouteModule};
use tre_compiler::compile_module;

#[test]
fn clusters_tiny_same_module_event_qrls_and_populates_manifest() {
    let src = r#"
export const MultiBtn = component$(() => {
  const count = useSignal(0);
  return (
    <div>
      <button onClick$={() => { count.value++; }}>+</button>
      <button onClick$={() => { count.value--; }}>-</button>
    </div>
  );
});
"#;
    let compiled = compile_module("src/routes/counter.tsx", src).expect("compile");
    let artifact = bundle_routes(
        &[CompiledRouteModule {
            route_pattern: "/counter".into(),
            output: compiled,
        }],
        BundleOptions::default(),
    );

    let route = artifact.manifest.routes.get("/counter").expect("route");
    assert_eq!(route.qrl_ids.len(), 3);
    // 1 component chunk + 1 clustered event chunk + 1 transpiled /_tre/kernel.js = 3 assets.
    assert_eq!(artifact.assets.len(), 3);
    let kernel_js = std::str::from_utf8(artifact.assets.get("/_tre/kernel.js").expect("kernel.js")).unwrap();
    assert!(kernel_js.contains("bootResumableKernel"));
    assert!(!kernel_js.contains("interface Signal"));
    assert!(kernel_js.contains("autoBootTre();"));
    for chunk in artifact.manifest.chunks.values().filter(|chunk| chunk.path.contains("/cluster_")) {
        let js = std::str::from_utf8(&artifact.assets[&chunk.path]).unwrap();
        assert!(js.contains(&format!("export const {}", chunk.symbol)));
        assert!(kernel_js.contains(&chunk.symbol));
    }
    let hints = artifact.manifest.critical_hints_for("/counter", 5);
    assert_eq!(hints.len(), 2);
    assert!(hints[0].starts_with("/_tre/cluster_"));

    let sample = b"hello gzip tre framework hello gzip tre framework";
    let gz = tre_bundler::gzip_bytes(sample);
    assert_eq!(&gz[..3], &[0x1f, 0x8b, 0x08]);
    assert_eq!(&gz[gz.len() - 4..], &(sample.len() as u32).to_le_bytes());

    let nav_src = r#"export const NavPage = component$(() => <a href="/about" tre:nav>About</a>);"#;
    let nav_mod = compile_module("src/routes/nav.tsx", nav_src).expect("compile nav");
    let nav_bundle = bundle_routes(
        &[CompiledRouteModule { route_pattern: "/nav".into(), output: nav_mod }],
        BundleOptions::default(),
    );
    assert!(nav_bundle.assets.contains_key("/_tre/enhance.js"));
}
