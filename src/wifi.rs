/*
    Author: hiimseoll@outlook.kr
    Date: 2026.07.28.
 */

//! cyw43 실행 태스크, 네트워크 스택 태스크, AP 연결/재연결, 서버 이벤트 전송.

use core::fmt::Write as _;
use core::sync::atomic::Ordering;

use cyw43_pio::PioSpi;
use embassy_net::tcp::TcpSocket;
use embassy_net::Stack;
use embassy_rp::gpio::Output;
use embassy_rp::peripherals::PIO0;
use embassy_time::{Duration, Timer};
use embedded_io_async::Write as _;
use heapless::String;
use embassy_futures::select::{select, Either};

use crate::types::{
    SharedControl, SERVER_ADDR, SERVER_HOST_HEADER, SERVER_PORT, WIFI_CONNECTED, WIFI_PASSWORD,
    WIFI_RETRY_INTERVAL, WIFI_SSID,
};

#[embassy_executor::task]
pub async fn cyw43_task(
    runner: cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>, cyw43::Cyw43439>,
) -> ! {
    runner.run().await
}

#[embassy_executor::task]
pub async fn net_task(mut runner: embassy_net::Runner<'static, cyw43::NetDriver<'static>>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
pub async fn wifi_task(control: &'static SharedControl, stack: Stack<'static>) {
    loop {
        if !WIFI_CONNECTED.load(Ordering::Relaxed) {
            let result = {
                let mut ctrl = control.lock().await;
                ctrl.join(WIFI_SSID, cyw43::JoinOptions::new(WIFI_PASSWORD.as_bytes())).await
            };
            match result {
                Ok(()) => {
                    defmt::info!("wifi joined, waiting for DHCP...");
                    stack.wait_config_up().await;
                    WIFI_CONNECTED.store(true, Ordering::Relaxed);
                    defmt::info!("wifi connected, ip acquired");
                    let mut ctrl = control.lock().await;
                    for _ in 0..2 {
                        ctrl.gpio_set(0, true).await;
                        Timer::after(Duration::from_millis(80)).await;
                        ctrl.gpio_set(0, false).await;
                        Timer::after(Duration::from_millis(80)).await;
                    }
                }
                Err(_) => {
                    defmt::warn!("wifi join failed, retry later");
                }
            }
        }
        Timer::after(WIFI_RETRY_INTERVAL).await;
    }
}

/// WiFi 연결 상태일 때만 이벤트를 서버(POST /events)로 전송.
pub async fn log_event(
    stack: Stack<'static>,
    lock_unlocked: bool,
    wrong_pin: bool,
    wrong_rhythm: bool,
    error: Option<f32>,
    retry_count: u8,
) {
    if !WIFI_CONNECTED.load(Ordering::Relaxed) {
        return;
    }

    let mut body: String<128> = String::new();
    let _ = match error {
        Some(e) => write!(
            body,
            "{{\"lock_unlocked\":{},\"wrong_pin\":{},\"wrong_rhythm\":{},\"reconstruction_error\":{},\"retry_count\":{}}}",
            lock_unlocked, wrong_pin, wrong_rhythm, e, retry_count
        ),
        None => write!(
            body,
            "{{\"lock_unlocked\":{},\"wrong_pin\":{},\"wrong_rhythm\":{},\"reconstruction_error\":null,\"retry_count\":{}}}",
            lock_unlocked, wrong_pin, wrong_rhythm, retry_count
        ),
    };

    let mut request: String<384> = String::new();
    let _ = write!(
        request,
        "POST /events HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        SERVER_HOST_HEADER,
        body.len(),
        body
    );

    let mut rx_buffer = [0u8; 256];
    let mut tx_buffer = [0u8; 512];
    let mut socket = TcpSocket::new(stack, &mut rx_buffer, &mut tx_buffer);
    socket.set_timeout(Some(Duration::from_secs(5)));

    match select(
        socket.connect((SERVER_ADDR, SERVER_PORT)),
        Timer::after(Duration::from_secs(5)),
    )
        .await
    {
        Either::First(Ok(())) => {}
        Either::First(Err(_)) => {
            defmt::warn!("db log: connect failed");
            return;
        }
        Either::Second(()) => {
            defmt::warn!("db log: connect timed out");
            return;
        }
    }
    
    if socket.write_all(request.as_bytes()).await.is_err() {
        defmt::warn!("db log: write failed");
        return;
    }

    let mut resp = [0u8; 32];
    match socket.read(&mut resp).await {
        Ok(n) if n > 0 => defmt::info!("db log: sent ({} byte response)", n),
        _ => defmt::warn!("db log: no response"),
    }
}