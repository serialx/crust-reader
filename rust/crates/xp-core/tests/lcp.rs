#![forbid(unsafe_code)]
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use xp_core::opds::license::{decode, License};

#[test]
fn sdk_license() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let oracle = std::env::temp_dir().join(format!("license-oracle-{}", std::process::id()));
    assert!(Command::new("c++")
        .current_dir(root)
        .args([
            "-std=c++17",
            "-Ifreeink-sdk/libs/book/ContentProtection/include",
            "-Ifreeink-sdk/libs/network/JsonSax/include",
            "test/reader_protection/LicenseOracle.cpp",
            "test/reader_protection/legacy/LcpLicense.cpp",
            "freeink-sdk/libs/network/JsonSax/src/StreamingJsonParser.cpp",
            "-o"
        ])
        .arg(&oracle)
        .status()
        .unwrap()
        .success());
    let sample = br#"{"id":"sample","provider":"p","encryption":{"user_key":{"text_hint":"\ud83d\ude00","key_check":"x"},"content_key":{"encrypted_value":"x"}}}"#;
    let mut cases: Vec<Vec<u8>> = (0..=sample.len()).map(|i| sample[..i].to_vec()).collect();
    for i in 0..sample.len() {
        for b in [0, b'"', b'\\', 255, b'[', b'}'] {
            let mut damaged = sample.to_vec();
            damaged[i] = b;
            cases.push(damaged);
        }
    }
    for n in [256, 257, 512, 513, 2047, 2048, 4096] {
        cases.push(
            [
                &sample[..sample.len() - 1],
                br#","provider":""#,
                &vec![b'a'; n],
                br#""}"#,
            ]
            .concat(),
        );
    }
    cases.extend([
        vec![b'['; 33],
        b"Y W=Jj".to_vec(),
        vec![b'A'; 80],
        b"Zg==".to_vec(),
    ]);
    let mut input = Vec::new();
    let mut expected = Vec::new();
    for case in cases {
        input.extend(&case);
        input.push(b'\n');
        let license = License::parse(&case);
        expected.push(license.is_ok() as u8);
        if let Ok(l) = license {
            for field in [l.provider, l.hint] {
                expected.extend((field.len() as u16).to_be_bytes());
                expected.extend(field);
            }
        }
        let mut output = [0; 32];
        expected.push(decode(&case, &mut output).map_or(255, |n| n as u8));
        expected.extend(output);
    }
    let mut child = Command::new(&oracle)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&input).unwrap());
    let result = child.wait_with_output().unwrap();
    writer.join().unwrap();
    std::fs::remove_file(oracle).unwrap();
    assert!(result.status.success());
    assert!(result.stdout == expected);
    expected[0] ^= 1;
    assert!(result.stdout != expected);
}
