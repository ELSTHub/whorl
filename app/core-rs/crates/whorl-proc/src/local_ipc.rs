//! Same-user stream transport for the desktop backend.

#[cfg(unix)]
#[path = "local_ipc_unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "local_ipc_windows.rs"]
mod platform;

pub use platform::{AcceptedStream, Listener, Stream, connect, endpoint};

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn private_endpoint_is_exclusive_and_accepts_successive_clients() {
        #[cfg(unix)]
        let (directory, address) = {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            let address = dir.path().join("server.sock");
            (dir, address)
        };
        #[cfg(windows)]
        let address = endpoint(&format!("test-{}", std::process::id()));

        let mut listener = Listener::bind(&address).unwrap();
        assert!(Listener::bind(&address).is_err());
        for message in [b"ping", b"pong"] {
            let (server, client) = tokio::join!(listener.accept(), connect(&address));
            let (mut server, mut client) = (server.unwrap(), client.unwrap());
            client.write_all(message).await.unwrap();
            let mut data = [0; 4];
            server.read_exact(&mut data).await.unwrap();
            assert_eq!(&data, message);
        }
        drop(listener);
        #[cfg(unix)]
        {
            assert!(!address.exists());
            let stale = std::os::unix::net::UnixListener::bind(&address).unwrap();
            drop(stale);
            let mut bound = None;
            for _ in 0..20 {
                match Listener::bind(&address) {
                    Ok(rebound) => {
                        bound = Some(rebound);
                        break;
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                    Err(err) => panic!("unexpected Listener::bind error: {err:?}"),
                }
            }
            assert!(
                bound.is_some(),
                "Listener::bind failed to recover stale socket after retries"
            );
            drop(bound);
            drop(directory);
        }
    }
}
