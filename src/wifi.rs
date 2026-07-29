/*
    Author: hiimseoll@outlook.kr
    Date: 2026.07.28.
 */

//! cyw43 실행 태스크, 네트워크 스택 태스크, AP 연결/재연결, 서버 이벤트 전송.
//! WiFi 미연결 시엔 이벤트를 최근 EVENT_BUFFER_CAPACITY개까지 링 버퍼에 쌓아뒀다가,
//! 재연결되는 순간 한꺼번에 전송한다(flush_event_buffer). RAM 버퍼라 전원이 끊기면
//! 유실된다 — 플래시 영구 저장은 추후 개선 과제로 보류.

use core::fmt::Write as _;
use core::sync::atomic::Ordering;

use cyw43_pio::PioSpi;
use embassy_futures::select::{select, Either};
use embassy_net::tcp::TcpSocket;
use embassy_net::Stack;
use embassy_rp::gpio::Output;
use embassy_rp::peripherals::PIO0;
use embassy_time::{Duration, Instant, Timer};
use embedded_io_async::Write as _;
use heapless::String;

use crate::types::{
    BufferedEvent, SharedControl, EVENT_BUFFER, SERVER_ADDR, SERVER_HOST_HEADER, SERVER_PORT,
    WIFI_CONNECTED, WIFI_PASSWORD, WIFI_RETRY_INTERVAL, WIFI_SSID,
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
        } else {
            // 이미 연결된 상태 — 버퍼에 남은 게 있으면 주기적으로 재시도 (비어있으면 즉시 반환)
            flush_event_buffer(stack).await;
        }
        Timer::after(WIFI_RETRY_INTERVAL).await;
    }
}

/// WiFi 연결 상태면 즉시 전송, 아니면 버퍼에 쌓아둔다(가득 차면 가장 오래된 것부터 버림).
pub async fn log_event(
    stack: Stack<'static>,
    lock_unlocked: bool,
    wrong_pin: bool,
    wrong_rhythm: bool,
    error: Option<f32>,
    retry_count: u8,
) {
    if !WIFI_CONNECTED.load(Ordering::Relaxed) {
        buffer_event(lock_unlocked, wrong_pin, wrong_rhythm, error, retry_count).await;
        return;
    }
    send_event(stack, lock_unlocked, wrong_pin, wrong_rhythm, error, retry_count, 0).await;
}

async fn buffer_event(
    lock_unlocked: bool,
    wrong_pin: bool,
    wrong_rhythm: bool,
    error: Option<f32>,
    retry_count: u8,
) {
    let event = BufferedEvent {
        lock_unlocked,
        wrong_pin,
        wrong_rhythm,
        reconstruction_error: error,
        retry_count,
        occurred_at: Instant::now(),
    };

    let mut buf = EVENT_BUFFER.lock().await;
    if buf.is_full() {
        let _ = buf.pop_front();
        defmt::warn!("event buffer full, dropping oldest buffered event");
    }
    let _ = buf.push_back(event);
    defmt::info!("wifi offline, buffered event ({} queued)", buf.len());
}

/// 버퍼에 쌓인 이벤트를 오래된 순서대로 전송 시도. 실패하면 그 이벤트를 다시 앞에
/// 넣어두고 중단 — 다음 주기(WIFI_RETRY_INTERVAL)에 이어서 재시도한다.
async fn flush_event_buffer(stack: Stack<'static>) {
    loop {
        let event = {
            let mut buf = EVENT_BUFFER.lock().await;
            buf.pop_front()
        };
        let Some(event) = event else {
            break;
        };

        let delay_secs = Instant::now()
            .saturating_duration_since(event.occurred_at)
            .as_secs() as u32;

        let sent = send_event(
            stack,
            event.lock_unlocked,
            event.wrong_pin,
            event.wrong_rhythm,
            event.reconstruction_error,
            event.retry_count,
            delay_secs,
        )
            .await;

        if !sent {
            let mut buf = EVENT_BUFFER.lock().await;
            let _ = buf.push_front(event);
            defmt::warn!("flush failed, will retry next cycle");
            break;
        }
    }
}

/// 서버(POST /events)로 이벤트 한 건 전송. 성공하면 true. `delay_secs`는 실제 발생
/// 후 얼마나 지나서 보내는지(버퍼링된 경우) — 서버가 event_at을 보정하는 데 쓴다.
async fn send_event(
    stack: Stack<'static>,
    lock_unlocked: bool,
    wrong_pin: bool,
    wrong_rhythm: bool,
    error: Option<f32>,
    retry_count: u8,
    delay_secs: u32,
) -> bool {
    let mut body: String<160> = String::new();
    let _ = match error {
        Some(e) => write!(
            body,
            "{{\"lock_unlocked\":{},\"wrong_pin\":{},\"wrong_rhythm\":{},\"reconstruction_error\":{},\"retry_count\":{},\"delay_secs\":{}}}",
            lock_unlocked, wrong_pin, wrong_rhythm, e, retry_count, delay_secs
        ),
        None => write!(
            body,
            "{{\"lock_unlocked\":{},\"wrong_pin\":{},\"wrong_rhythm\":{},\"reconstruction_error\":null,\"retry_count\":{},\"delay_secs\":{}}}",
            lock_unlocked, wrong_pin, wrong_rhythm, retry_count, delay_secs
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
            return false;
        }
        Either::Second(()) => {
            defmt::warn!("db log: connect timed out");
            return false;
        }
    }

    if socket.write_all(request.as_bytes()).await.is_err() {
        defmt::warn!("db log: write failed");
        return false;
    }

    let mut resp = [0u8; 32];
    match socket.read(&mut resp).await {
        Ok(n) if n > 0 => {
            defmt::info!("db log: sent ({} byte response)", n);
            true
        }
        _ => {
            defmt::warn!("db log: no response");
            false
        }
    }
}