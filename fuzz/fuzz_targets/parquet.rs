//! Hostile Parquet pre-validation and `Parquet.Document` decoding (`pbi_m`).
//!
//! Invariants: never panics and never produces an internal evaluator error on arbitrary bytes.
#![no_main]

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use libfuzzer_sys::fuzz_target;
use pbi_m::{
    BlobEntry, BlobResolver, Engine, EvalOptions, Limits, MError, ResolverError, validate_parquet,
};

#[derive(Debug)]
struct RawBlob(Vec<u8>);

impl BlobResolver for RawBlob {
    fn list(&self, _container_url: &str) -> Result<Vec<BlobEntry>, ResolverError> {
        Ok(vec![BlobEntry {
            name: "fuzz.parquet".to_owned(),
            size: Some(self.0.len() as u64),
            modified: None,
        }])
    }

    fn open(&self, _container_url: &str, _name: &str) -> Result<Vec<u8>, ResolverError> {
        Ok(self.0.clone())
    }
}

fuzz_target!(|data: &[u8]| {
    let _ = validate_parquet(data, Some(256));

    let engine = Engine::new(EvalOptions {
        resolver: Arc::new(RawBlob(data.to_vec())),
        limits: Limits {
            max_rows: 256,
            max_table_rows: 256,
            max_table_bytes: 256 * 1024,
            max_steps: 20_000,
            max_depth: 64,
            max_binary_bytes: 256 * 1024,
        },
        cancel: Arc::new(AtomicBool::new(false)),
        ..EvalOptions::default()
    });
    let query = r#"let B = AzureStorage.Blobs("https://fuzz.invalid") in Parquet.Document(B{[Name="fuzz.parquet"]}[Content])"#;
    if let Err(MError::Internal(message)) = engine.evaluate(query) {
        panic!("internal error on Parquet fuzz input: {message}");
    }
});
