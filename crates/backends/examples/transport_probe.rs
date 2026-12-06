//! 无凭据原生 TLS 探测；只连接并读取欢迎信息，不发送 LOGIN。
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).expect("host argument");
    let started = Instant::now();
    if host.starts_with("https://") {
        for direct in [false, true] {
            let builder = reqwest::Client::builder().timeout(Duration::from_secs(12));
            let client = if direct { builder.no_proxy() } else { builder }
                .build()
                .expect("client");
            let start = Instant::now();
            let response = client.get(&host).send().await;
            let status = response.as_ref().ok().map(|r| r.status().as_u16());
            let timed_out = response
                .as_ref()
                .err()
                .is_some_and(reqwest::Error::is_timeout);
            println!(
                "{}",
                serde_json::json!({"direct":direct,"status":status,"timed_out":timed_out,"elapsed_ms":start.elapsed().as_millis(),"uses_credentials":false})
            );
        }
        return;
    }
    let result = tokio::time::timeout(Duration::from_secs(15), async {
        let tcp = tokio::net::TcpStream::connect((host.as_str(), 993))
            .await
            .map_err(|e| e.to_string())?;
        let mut tls = async_native_tls::TlsConnector::new()
            .connect(&host, tcp)
            .await
            .map_err(|e| e.to_string())?;
        let mut buffer = [0_u8; 1024];
        let count = tls.read(&mut buffer).await.map_err(|e| e.to_string())?;
        Ok::<_, String>(count > 0)
    })
    .await;
    println!(
        "{}",
        serde_json::json!({"elapsed_ms":started.elapsed().as_millis(), "result":format!("{result:?}"), "uses_credentials":false})
    );
}
