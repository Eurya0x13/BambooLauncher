use std::net::TcpListener;

use super::*;

#[test]
fn terracotta_checks_room_codes_before_starting_the_backend() {
    for code in ["u/7000-0000-0000-0000", "U/7OOO-OOOO-OOOO-OOOO"] {
        assert!(terracotta::Mode::join(code).is_ok());
    }

    for code in [
        "U/8000-0000-0000-0000",
        "U/7000-0000-0000",
        "U/7000-0000-0000-0000-",
        "U/7000-0000-0000-000!",
    ] {
        assert!(terracotta::Mode::join(code).is_err());
    }
}

#[test]
fn parses_dns_ipv4_and_ipv6_and_rejects_other_url_parts() -> Result<()> {
    for (input, expected) in [
        ("EXAMPLE.org:25565", "example.org"),
        ("127.0.0.1:1234", "127.0.0.1:1234"),
        ("::1", "[::1]"),
        ("[::1]:25566", "[::1]:25566"),
    ] {
        let address: ServerAddress = input.parse()?;
        assert_eq!(address.to_string(), expected);
        assert_eq!(
            serde_json::from_str::<ServerAddress>(&serde_json::to_string(&address)?)?,
            address
        );
    }

    for input in [
        "",
        "localhost:0",
        "-host",
        "https://host",
        "host/path",
        "host?a=b",
        "[oops]",
        "host:65536",
    ] {
        assert!(input.parse::<ServerAddress>().is_err(), "{input}");
    }

    Ok(())
}

#[test]
fn reads_minecraft_status_and_rejects_oversized_packets() -> Result<()> {
    for oversized in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address: ServerAddress = listener.local_addr()?.to_string().parse()?;
        let server = std::thread::spawn(move || -> Result<()> {
            let (mut stream, _) = listener.accept()?;
            let length = decode(&mut stream)? as usize;
            let mut handshake = vec![0; length];

            stream.read_exact(&mut handshake)?;
            assert_eq!((handshake[0], handshake[length - 1]), (0, 1));
            let mut request = [0; 2];
            stream.read_exact(&mut request)?;
            assert_eq!(request, [1, 0]);
            let mut response = Vec::new();
            if oversized {
                encode(LIMIT + 1, &mut response);
            } else {
                let body = br#"{"version":{"name":"26.3"},"players":{"online":2,"max":8}}"#;
                let mut packet = vec![0];
                encode(body.len() as i32, &mut packet);
                packet.extend(body);
                encode(packet.len() as i32, &mut response);
                response.extend(packet);
            }

            stream.write_all(&response)?;

            Ok(())
        });
        let status = status(&address);

        server.join().unwrap()?;

        if oversized {
            assert!(status.is_err());
        } else {
            let status = status?;
            assert_eq!((status.players.online, status.players.max), (2, 8));
        }
    }

    Ok(())
}

#[test]
fn terracotta_invitations_round_trip_and_preserve_raw_codes() {
    use terracotta::{Mode, RoomInvite};
    let code = "U/7000-0000-0000-0000";
    let nodes = vec![
        "wss://relay.example.org/ET".into(),
        "tcp://1.2.3.4:39409".into(),
    ];
    let text = RoomInvite::share(code, &nodes).unwrap();

    let Mode::Guest(parsed) = Mode::join(&text).unwrap() else {
        panic!()
    };

    assert_eq!(parsed.room, code);
    assert_eq!(parsed.nodes, nodes);

    let Mode::Guest(legacy) = Mode::join(code).unwrap() else {
        panic!()
    };

    assert!(legacy.nodes.is_empty());
    assert!(RoomInvite::share(code, &[]).is_none());

    for invalid in [
        "file:///tmp/room",
        "http://127.0.0.1",
        "tcp://10.0.0.8:1234",
        "tcp://0x7f.0x0.0x0.0x1:1234",
        "tcp://127.1:1234",
        "tcp://localhost:1234",
        "wss://a.local/",
        "tcp://[::1]:1234",
        "wss://name:pass@relay.org/",
    ] {
        assert!(Mode::join(&format!("bamboo://room/{code}?node={invalid}")).is_err());
    }

    assert!(Mode::join(&text.replace("7000", "8000")).is_err());
    let long_path = "%".repeat(450);
    let long_nodes = (0..8)
        .map(|n| format!("wss://relay{n}.example.org/{long_path}"))
        .collect::<Vec<_>>();
    let bounded = RoomInvite::share(code, &long_nodes).unwrap();

    let Mode::Guest(reparsed) = Mode::join(&bounded).unwrap() else {
        panic!()
    };

    assert!(!reparsed.nodes.is_empty() && reparsed.nodes.len() < long_nodes.len());
    assert!(
        Mode::join(&format!(
            "bamboo://room/{code}?{}",
            vec!["node=tcp://1.2.3.4:1"; 9].join("&")
        ))
        .is_err()
    );
}
