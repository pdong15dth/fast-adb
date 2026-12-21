/**
 * [INPUT]: aggregates auth, error, pairing, shell_v2, sideload, smart_socket, sync, and transport_packet submodules
 * [OUTPUT]: exports all public ADB wire protocol types, constants, and async codecs
 * [POS]: root of crate fast-adb-protocol; zero dependency on OS subprocesses or higher-level fast-adb crates
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
pub mod auth;
pub mod error;
pub mod pairing;
pub mod shell_v2;
pub mod sideload;
pub mod smart_socket;
pub mod sync;
pub mod transport_packet;

pub use auth::AdbKeyPair;
pub use error::{ProtocolError, Result};
pub use pairing::{
    NoVerifyServerCert, PAIRING_TYPE_PEER_INFO, PAIRING_TYPE_SPAKE2_MSG, PEER_INFO_SIZE,
    PEER_INFO_TYPE_DEVICE_GUID, PEER_INFO_TYPE_RSA_PUB_KEY, PairingResult,
    build_tls_client_config, decode_peer_info, decrypt_peer_info, derive_pairing_aes_key,
    encode_peer_info, encrypt_peer_info, pair_wireless_device,
};
pub use shell_v2::{
    ID_CLOSE_STDIN, ID_EXIT, ID_STDERR, ID_STDIN, ID_STDOUT, ID_WINDOW_SIZE_CHANGE, ShellOutput,
    encode_shell_v2_packet, encode_window_size, read_shell_v2_output, read_shell_v2_packet,
};
pub use sideload::{SIDELOAD_BLOCK_SIZE, SideloadStats, run_sideload_stream};
pub use smart_socket::{
    encode_smart_command, read_length_prefixed, read_length_prefixed_string, read_smart_command,
    read_status, write_fail, write_okay, write_okay_with_payload, write_smart_command,
};
pub use sync::{
    SYNC_DATA_MAX, SYNC_FLAG_BROTLI, SYNC_FLAG_DRY_RUN, SYNC_FLAG_LZ4, SYNC_FLAG_NONE,
    SyncCompression, SyncDirEntry, SyncStat, SyncStatV2, compress_payload, decompress_payload,
    sync_list, sync_quit, sync_recv, sync_recv_v2, sync_send, sync_send_v2, sync_stat,
    sync_stat_v2,
};
pub use transport_packet::{
    A_AUTH, A_CLSE, A_CNXN, A_OKAY, A_OPEN, A_STLS, A_STLS_VERSION, A_SYNC, A_VERSION, A_WRTE,
    ADB_AUTH_RSAPUBLICKEY, ADB_AUTH_SIGNATURE, ADB_AUTH_TOKEN, AdbMessage, HEADER_SIZE,
    MAX_PAYLOAD_V1, MAX_PAYLOAD_V2, host_banner,
};

#[cfg(test)]
mod tests {
    use super::*;
    use spake2::{Ed25519Group, Identity, Password, Spake2};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn smart_command_encoding() {
        assert_eq!(encode_smart_command("host:version"), b"000chost:version");
        assert_eq!(encode_smart_command("host:devices-l"), b"000ehost:devices-l");
    }

    #[tokio::test]
    async fn smart_socket_status_roundtrip() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let t = tokio::spawn(async move {
            let cmd = read_smart_command(&mut server).await.unwrap();
            assert_eq!(cmd, "host:version");
            write_okay_with_payload(&mut server, "0029").await.unwrap();
        });
        write_smart_command(&mut client, "host:version").await.unwrap();
        read_status(&mut client).await.unwrap();
        let ver = read_length_prefixed_string(&mut client).await.unwrap();
        assert_eq!(ver, "0029");
        t.await.unwrap();
    }

    #[tokio::test]
    async fn transport_packet_roundtrip_and_stls() {
        let payload = b"shell:echo hello\0";
        let msg = AdbMessage::new(A_OPEN, 7, 0, payload.to_vec());
        let expected_sum: u32 = payload.iter().map(|&b| b as u32).sum();
        assert_eq!(AdbMessage::checksum(payload), expected_sum);

        let encoded = msg.encode();
        let mut cursor = std::io::Cursor::new(encoded.to_vec());
        let decoded = AdbMessage::read_from(&mut cursor, MAX_PAYLOAD_V2).await.unwrap();
        assert_eq!(decoded, msg);

        let stls = AdbMessage::stls();
        assert_eq!(stls.command, A_STLS);
        assert_eq!(stls.arg0, A_STLS_VERSION);
    }

    #[test]
    fn rsa_keypair_prehash_sign_verify_and_save() {
        let kp = AdbKeyPair::generate().unwrap();
        let token = [0xabu8; 20];
        let sig = kp.sign_token(&token).unwrap();
        assert_eq!(sig.len(), 256);
        assert!(kp.verify_token_signature(&token, &sig));
        assert!(!kp.verify_token_signature(&[0x00u8; 20], &sig));

        let dir = std::env::temp_dir().join("fast_adb_proto_keygen_test");
        let priv_p = dir.join("testkey");
        let pub_p = dir.join("testkey.pub");
        kp.save_to_files(&priv_p, &pub_p).unwrap();
        let loaded = AdbKeyPair::load_from_files(&priv_p, Some(&pub_p)).unwrap();
        assert!(loaded.verify_token_signature(&token, &sig));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_compression_lz4_brotli_zstd_roundtrip() {
        let src = b"fast-adb compressed transfer payload ".repeat(128);
        let lz4 = compress_payload(&src, SyncCompression::Lz4).unwrap();
        assert!(lz4.len() < src.len());
        assert_eq!(decompress_payload(&lz4, SyncCompression::Lz4).unwrap(), src);

        let br = compress_payload(&src, SyncCompression::Brotli).unwrap();
        assert!(br.len() < src.len());
        assert_eq!(decompress_payload(&br, SyncCompression::Brotli).unwrap(), src);

        let zs = compress_payload(&src, SyncCompression::Zstd).unwrap();
        assert!(zs.len() < src.len());
        assert_eq!(decompress_payload(&zs, SyncCompression::Zstd).unwrap(), src);
    }

    #[tokio::test]
    async fn sync_stat_send_recv_list_roundtrip() {
        let (mut client, mut server) = tokio::io::duplex(256 * 1024);
        let expected = vec![42u8; SYNC_DATA_MAX + 123];
        let expected_clone = expected.clone();

        let srv = tokio::spawn(async move {
            let mut op = [0u8; 8];
            // STAT
            server.read_exact(&mut op).await.unwrap();
            assert_eq!(&op[0..4], b"STAT");
            let plen = u32::from_le_bytes(op[4..8].try_into().unwrap()) as usize;
            let mut path = vec![0u8; plen];
            server.read_exact(&mut path).await.unwrap();
            let mut resp = [0u8; 16];
            resp[0..4].copy_from_slice(b"STAT");
            resp[4..8].copy_from_slice(&0o100644u32.to_le_bytes());
            resp[8..12].copy_from_slice(&(expected_clone.len() as u32).to_le_bytes());
            resp[12..16].copy_from_slice(&12345u32.to_le_bytes());
            server.write_all(&resp).await.unwrap();

            // LIST
            server.read_exact(&mut op).await.unwrap();
            assert_eq!(&op[0..4], b"LIST");
            let llen = u32::from_le_bytes(op[4..8].try_into().unwrap()) as usize;
            let mut lpath = vec![0u8; llen];
            server.read_exact(&mut lpath).await.unwrap();
            let name = b"hello.txt";
            let mut dent = [0u8; 20];
            dent[0..4].copy_from_slice(b"DENT");
            dent[4..8].copy_from_slice(&0o100644u32.to_le_bytes());
            dent[8..12].copy_from_slice(&5u32.to_le_bytes());
            dent[12..16].copy_from_slice(&99u32.to_le_bytes());
            dent[16..20].copy_from_slice(&(name.len() as u32).to_le_bytes());
            server.write_all(&dent).await.unwrap();
            server.write_all(name).await.unwrap();
            server.write_all(b"DONE").await.unwrap();
            server.write_all(&[0u8; 16]).await.unwrap();

            // SEND
            server.read_exact(&mut op).await.unwrap();
            assert_eq!(&op[0..4], b"SEND");
            let slen = u32::from_le_bytes(op[4..8].try_into().unwrap()) as usize;
            let mut spec = vec![0u8; slen];
            server.read_exact(&mut spec).await.unwrap();
            let mut received = Vec::new();
            loop {
                server.read_exact(&mut op).await.unwrap();
                let tag = &op[0..4];
                let len = u32::from_le_bytes(op[4..8].try_into().unwrap()) as usize;
                if tag == b"DATA" {
                    let s = received.len();
                    received.resize(s + len, 0);
                    server.read_exact(&mut received[s..]).await.unwrap();
                } else {
                    assert_eq!(tag, b"DONE");
                    break;
                }
            }
            assert_eq!(received, expected_clone);
            server.write_all(b"OKAY\0\0\0\0").await.unwrap();

            // RECV
            server.read_exact(&mut op).await.unwrap();
            assert_eq!(&op[0..4], b"RECV");
            let rlen = u32::from_le_bytes(op[4..8].try_into().unwrap()) as usize;
            let mut rpath = vec![0u8; rlen];
            server.read_exact(&mut rpath).await.unwrap();
            for chunk in received.chunks(SYNC_DATA_MAX) {
                let mut hdr = [0u8; 8];
                hdr[0..4].copy_from_slice(b"DATA");
                hdr[4..8].copy_from_slice(&(chunk.len() as u32).to_le_bytes());
                server.write_all(&hdr).await.unwrap();
                server.write_all(chunk).await.unwrap();
            }
            server.write_all(b"DONE\0\0\0\0").await.unwrap();

            // QUIT
            server.read_exact(&mut op).await.unwrap();
            assert_eq!(&op[0..4], b"QUIT");
        });

        let st = sync_stat(&mut client, "/data/local/tmp/test").await.unwrap();
        assert_eq!(st.size as usize, expected.len());
        let list = sync_list(&mut client, "/data/local/tmp").await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "hello.txt");
        sync_send(&mut client, "/data/local/tmp/test", 0o644, &expected)
            .await
            .unwrap();
        let got = sync_recv(&mut client, "/data/local/tmp/test").await.unwrap();
        assert_eq!(got, expected);
        sync_quit(&mut client).await.unwrap();
        srv.await.unwrap();
    }

    #[tokio::test]
    async fn shell_v2_encode_decode_roundtrip() {
        let (mut client, mut server) = tokio::io::duplex(256);
        let t = tokio::spawn(async move {
            server.write_all(&encode_window_size(24, 80)).await.unwrap();
            server
                .write_all(&encode_shell_v2_packet(ID_STDOUT, b"ok"))
                .await
                .unwrap();
            server
                .write_all(&encode_shell_v2_packet(ID_STDERR, b"err"))
                .await
                .unwrap();
            server
                .write_all(&encode_shell_v2_packet(ID_EXIT, &[7u8]))
                .await
                .unwrap();
        });
        let out = read_shell_v2_output(&mut client).await.unwrap();
        assert_eq!(out.stdout, b"ok");
        assert_eq!(out.stderr, b"err");
        assert_eq!(out.exit_code, 7);
        t.await.unwrap();
    }

    #[test]
    fn pairing_spake2_hkdf_aes_gcm_peer_info_roundtrip() {
        let password = b"123456-tls-exported-secret";
        let (sa, msg_a) = Spake2::<Ed25519Group>::start_a(
            &Password::new(password),
            &Identity::new(b"adb pair client"),
            &Identity::new(b"adb pair server"),
        );
        let (sb, msg_b) = Spake2::<Ed25519Group>::start_b(
            &Password::new(password),
            &Identity::new(b"adb pair client"),
            &Identity::new(b"adb pair server"),
        );
        let key_a = derive_pairing_aes_key(&sa.finish(&msg_b).unwrap()).unwrap();
        let key_b = derive_pairing_aes_key(&sb.finish(&msg_a).unwrap()).unwrap();
        assert_eq!(key_a, key_b);

        let info = encode_peer_info(PEER_INFO_TYPE_DEVICE_GUID, b"adb-test-guid");
        let ct = encrypt_peer_info(&key_a, 0, &info).unwrap();
        let pt = decrypt_peer_info(&key_b, 0, &ct).unwrap();
        let (t, guid) = decode_peer_info(&pt).unwrap();
        assert_eq!(t, PEER_INFO_TYPE_DEVICE_GUID);
        assert_eq!(guid, "adb-test-guid");
    }

    #[tokio::test]
    async fn sideload_block_streaming_roundtrip() {
        let ota = vec![9u8; 100];
        let (mut client, mut server) = tokio::io::duplex(4096);
        let t = tokio::spawn(async move {
            server.write_all(b"00000000").await.unwrap();
            let mut b0 = vec![0u8; 64];
            server.read_exact(&mut b0).await.unwrap();
            assert_eq!(b0, vec![9u8; 64]);

            server.write_all(b"00000001").await.unwrap();
            let mut b1 = vec![0u8; 36];
            server.read_exact(&mut b1).await.unwrap();
            assert_eq!(b1, vec![9u8; 36]);

            server.write_all(b"DONEDONE").await.unwrap();
        });
        let stats = run_sideload_stream(&mut client, &ota, 64).await.unwrap();
        assert_eq!(stats.blocks_sent, 2);
        assert_eq!(stats.bytes_sent, 100);
        t.await.unwrap();
    }
}
