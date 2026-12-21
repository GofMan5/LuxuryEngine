use luxury_assets::{GltfError, load_gltf_with, load_wav_from_bytes};
use serde_json::json;

fn minimal_gltf_with_buffer_uri(uri: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "uri": uri, "byteLength": 4 }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 4 }],
        "accessors": [{
            "bufferView": 0,
            "componentType": 5126,
            "count": 1,
            "type": "SCALAR"
        }],
        "meshes": [{ "primitives": [{ "attributes": {} }] }],
        "nodes": [{ "mesh": 0 }],
        "scenes": [{ "nodes": [0] }],
        "scene": 0
    }))
    .unwrap()
}

fn minimal_gltf_with_image_uri(uri: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "asset": { "version": "2.0" },
        "images": [{ "uri": uri }],
        "buffers": [],
        "meshes": [],
        "nodes": [],
        "scenes": [],
        "scene": 0
    }))
    .unwrap()
}

#[test]
fn gltf_rejects_windows_and_portable_uri_escapes_before_reading() {
    let escapes = [
        "",
        "../win.ini",
        "..\\win.ini",
        "sub/../win.ini",
        "sub\\tri.bin",
        "C:\\Windows\\win.ini",
        "C:tri.bin",
        "\\Windows\\win.ini",
        "/etc/passwd",
        "\\\\?\\C:\\Windows\\win.ini",
        "\\\\server\\share\\file.bin",
        "tri.bin:stream",
        "tri.bin.",
        "tri.bin ",
        "CON",
        "NUL.bin",
        "COM1.png",
        "LPT1",
        "CONIN$",
        "a//b.bin",
        "./tri.bin",
        "tri\0.bin",
        "file:///C:/Windows/win.ini",
        "http://example.com/tri.bin",
        "data:application/octet-stream;base64,AAAA",
    ];

    use std::sync::atomic::{AtomicBool, Ordering};
    for uri in escapes {
        let called = AtomicBool::new(false);
        let doc = minimal_gltf_with_buffer_uri(uri);
        let err = load_gltf_with(&doc, |_| {
            called.store(true, Ordering::Relaxed);
            Err(GltfError::Io("reader must never be called".to_owned()))
        })
        .unwrap_err();
        assert!(
            !called.load(Ordering::Relaxed),
            "buffer uri {uri:?} bypassed URI validation and reached reader"
        );
        assert!(
            matches!(err, GltfError::Unsupported(_)),
            "unexpected error for buffer uri {uri:?}: {err:?}"
        );

        let img_called = AtomicBool::new(false);
        let img_doc = minimal_gltf_with_image_uri(uri);
        let img_err = load_gltf_with(&img_doc, |_| {
            img_called.store(true, Ordering::Relaxed);
            Err(GltfError::Io("reader must never be called".to_owned()))
        })
        .unwrap_err();
        assert!(
            !img_called.load(Ordering::Relaxed),
            "image uri {uri:?} bypassed URI validation and reached reader"
        );
        assert!(
            matches!(img_err, GltfError::Unsupported(_)),
            "unexpected error for image uri {uri:?}: {img_err:?}"
        );
    }
}

#[test]
fn wav_and_gltf_reject_truncated_and_crafted_inputs_without_panic() {
    let mut valid_wav = Vec::with_capacity(48);
    valid_wav.extend_from_slice(b"RIFF");
    valid_wav.extend_from_slice(&40u32.to_le_bytes());
    valid_wav.extend_from_slice(b"WAVE");
    valid_wav.extend_from_slice(b"fmt ");
    valid_wav.extend_from_slice(&16u32.to_le_bytes());
    valid_wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    valid_wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    valid_wav.extend_from_slice(&44100u32.to_le_bytes());
    valid_wav.extend_from_slice(&88200u32.to_le_bytes());
    valid_wav.extend_from_slice(&2u16.to_le_bytes());
    valid_wav.extend_from_slice(&16u16.to_le_bytes());
    valid_wav.extend_from_slice(b"data");
    valid_wav.extend_from_slice(&4u32.to_le_bytes());
    valid_wav.extend_from_slice(&[0u8; 4]);
    assert!(load_wav_from_bytes(&valid_wav).is_ok());

    for len in 0..valid_wav.len() {
        let _ = load_wav_from_bytes(&valid_wav[..len]);
    }
    let mut giant_data = valid_wav.clone();
    giant_data[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(load_wav_from_bytes(&giant_data).is_err());

    let bad_gltfs: [&[u8]; 4] = [
        b"",
        b"{not-json",
        br#"{"asset":{"version":"2.0"}"#,
        b"\xff\xfe\xfd",
    ];
    for bytes in bad_gltfs {
        assert!(load_gltf_with(bytes, |_| Err(GltfError::Io("no".into()))).is_err());
    }
}
