//! The check of the packages' programs (`scripts/conferir-nomes.sh`) still refuses what it must: its own
//! test, run with every other one. It is here because `koema-config` is the crate every program links
//! and the one that already runs the scripts of the repository; it builds nothing.

#[test]
fn the_check_of_the_packages_programs_passes_its_own_test() {
    let test =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/testes/conferir-nomes.sh");
    let output = std::process::Command::new(test).output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert_eq!(output.stdout, b"conferir-nomes: ok\n", "it went to its end");
}
