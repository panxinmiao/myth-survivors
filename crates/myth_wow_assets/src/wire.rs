//! Same-build CPU payloads across an isolated browser Worker. Not a disk cache format.
use anyhow::{ensure, Result};
use bincode::Options;
use serde::{de::DeserializeOwned, Serialize};

pub const MAX_PAYLOAD: usize = 512 * 1024 * 1024;
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    Ok(bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_PAYLOAD as u64)
        .serialize(value)?)
}
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    ensure!(
        bytes.len() <= MAX_PAYLOAD,
        "Worker payload exceeds CPU transfer limit"
    );
    Ok(bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_PAYLOAD as u64)
        .reject_trailing_bytes()
        .deserialize(bytes)?)
}

/// serde_json::Value uses deserialize_any, which binary schemas intentionally omit.
pub mod json {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(
        value: &serde_json::Value,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<serde_json::Value, D::Error> {
        let text = String::deserialize(deserializer)?;
        serde_json::from_str(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn binary_round_trip_preserves_bits_and_rejects_trailing_data() {
        let value = (
            vec![0u8, 255, 1, 128],
            vec![-0.0f32, 2.5, f32::MIN_POSITIVE],
        );
        let bytes = super::encode(&value).unwrap();
        let decoded: (Vec<u8>, Vec<f32>) = super::decode(&bytes).unwrap();
        assert_eq!(value.0, decoded.0);
        assert_eq!(
            value.1.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            decoded.1.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        let mut bad = bytes;
        bad.push(0);
        assert!(super::decode::<(Vec<u8>, Vec<f32>)>(&bad).is_err());
    }
}
