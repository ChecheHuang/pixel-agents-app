//! 工坊對外的連線入口（127.0.0.1:3100）：主畫面的網頁、`/ws`、`/terminal/<id>` 都連這裡。
//! 現在每條連線原封轉給 Node 的 pixel-agents server（它改聽內部的埠）；後端逐塊搬到 Rust 時，
//! 在這裡依路徑決定哪些由 Rust 自己處理（docs/takeover-plan.md 第二階段）。
//! 轉送是位元組層級的、不解析 HTTP：Host／Origin 標頭原樣過去，Node 的同源與權杖檢查照舊成立。

use std::{
    net::{SocketAddr, TcpListener as StdListener},
    time::Duration,
};
use tokio::net::{TcpListener, TcpStream};

// accept 失敗（例如一時開不了更多連線）後等一下再試，不要空轉
const ACCEPT_RETRY: Duration = Duration::from_millis(200);

pub struct Ports {
    pub listen: u16,
    pub upstream: u16,
}

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// 佔住入口的埠並開始轉送。埠佔不到就回錯誤，呼叫端可以在開 server 之前就告訴使用者
pub fn start(Ports { listen, upstream }: Ports) -> Result<SocketAddr, String> {
    let listener = StdListener::bind(loopback(listen)).map_err(|e| format!("佔不到 127.0.0.1:{listen}：{e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn(accept_connections(listener, loopback(upstream)));
    Ok(address)
}

async fn accept_connections(listener: StdListener, upstream: SocketAddr) {
    let listener = match TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(e) => return eprintln!("[gateway] 入口開不起來：{e}"),
    };
    loop {
        match listener.accept().await {
            Ok((client, _)) => {
                tauri::async_runtime::spawn(relay(client, upstream));
            }
            Err(e) => {
                eprintln!("[gateway] 接不到連線：{e}");
                tokio::time::sleep(ACCEPT_RETRY).await;
            }
        }
    }
}

/// 一條連線兩個方向照抄到任一邊關閉。連不上 server（還沒起來、已關閉）就直接關掉，瀏覽器會自己重試
async fn relay(mut client: TcpStream, upstream: SocketAddr) {
    let Ok(mut server) = TcpStream::connect(upstream).await else {
        return;
    };
    // 終端機一次只送幾個位元組（按鍵、游標），等著湊封包會讓打字有延遲
    let _ = client.set_nodelay(true);
    let _ = server.set_nodelay(true);
    // 任一邊斷線在這裡是正常結束（關分頁、server 重啟），沒有可以處理的事
    let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn bytes_pass_through_unchanged_in_both_directions() {
        let upstream = StdListener::bind(loopback(0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = upstream.accept().unwrap();
            let mut request = [0u8; 64];
            let read = stream.read(&mut request).unwrap();
            stream.write_all(b"reply:").unwrap();
            stream.write_all(&request[..read]).unwrap();
        });
        let gateway = start(Ports { listen: 0, upstream: upstream_port }).unwrap();

        let mut client = std::net::TcpStream::connect(gateway).unwrap();
        client.write_all(b"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:3100\r\n\r\n").unwrap();
        let mut reply = Vec::new();
        client.read_to_end(&mut reply).unwrap();
        server.join().unwrap();

        assert_eq!(reply, b"reply:GET /ws HTTP/1.1\r\nHost: 127.0.0.1:3100\r\n\r\n");
    }

    #[test]
    fn a_taken_port_is_reported_instead_of_silently_ignored() {
        let taken = StdListener::bind(loopback(0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(start(Ports { listen: port, upstream: 1 }).is_err());
    }
}
