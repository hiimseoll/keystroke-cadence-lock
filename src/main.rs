
 /*
    Author: hiimseoll
    Date: 2026.07.27.

 */

#![no_std]
#![no_main]

mod model;

use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, Ordering};
use cyw43::{aligned_bytes, JoinOptions};
use cyw43_pio::{DEFAULT_CLOCK_DIVIDER, PioSpi};
use embassy_executor::Spawner;
use embassy_net::tcp::TcpSocket;
use embassy_net::{Config as NetConfig, Ipv4Address, Stack, StackResources};
use embassy_rp::clocks::RoscRng;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, PIO0};
use embassy_rp::pio::{InterruptHandler as PioInterruptHandler, Pio};
use embassy_rp::pwm::{Config as PwmConfig, Pwm};
use embassy_rp::uart::{Config as UartConfig, UartTx};
use embassy_rp::{bind_interrupts, dma};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Instant, Timer};
use embedded_io_async::Write as _;
use heapless::{String, Vec};
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

 bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => PioInterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>;
});

#[defmt::panic_handler]
fn panic() -> ! {
    panic_probe::hard_fault();
}

const ROWS: usize = 4;
const COLS: usize = 4;
const DEBOUNCE_MS: u64 = 15;
const MAX_DIGITS: usize = 8;
const UNUSED: char = ' ';

// 행0(S1~4)=미사용, 행1(S5~8), 행2(S9~12), 행3(S13~16)
const KEYMAP: [[char; COLS]; ROWS] = [
    [UNUSED, UNUSED, UNUSED, UNUSED],
    ['3', '6', '9', '#'],
    ['2', '5', '8', '0'],
    ['1', '4', '7', '*'],
];

// TODO: 실제 등록한 4자리 PIN으로 교체
const REGISTERED_PIN: [u8; 4] = [1, 2, 2, 1];

const NOTE_C3_HZ: u32 = 131; // 도
const NOTE_D3_HZ: u32 = 196; // 솔

// TODO: 실제 AP 정보로 교체
const WIFI_SSID: &str = "KCCI601";
const WIFI_PASSWORD: &str = "@kcci601@";
const WIFI_RETRY_INTERVAL: Duration = Duration::from_secs(5); // 일단 짧게, 안정화되면 늘릴 것

 // server infos
const SERVER_ADDR: Ipv4Address = Ipv4Address::new(34, 168, 134, 105);
const SERVER_PORT: u16 = 8080;
const SERVER_HOST_HEADER: &str = "34.168.134.105:8080";

type SharedControl = Mutex<NoopRawMutex, cyw43::Control<'static>>;

static WIFI_CONNECTED: AtomicBool = AtomicBool::new(false);

enum AuthOutcome {
    Empty,
    Success,
    WrongPin,
    RhythmAnomaly(f32),
}

#[embassy_executor::task]
async fn cyw43_task(
    runner: cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>, cyw43::Cyw43439>,
) -> ! {
    runner.run().await
}

 #[embassy_executor::task]
async fn net_task(mut runner: embassy_net::Runner<'static, cyw43::NetDriver<'static>>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn wifi_task(control: &'static SharedControl, stack: Stack<'static>) {
    loop {
        if !WIFI_CONNECTED.load(Ordering::Relaxed) {
            let result = {
                let mut ctrl = control.lock().await;
                ctrl.join(WIFI_SSID, JoinOptions::new(WIFI_PASSWORD.as_bytes())).await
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
#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    let fw = aligned_bytes!("../cyw43-firmware/43439A0.bin");
    let clm = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");
    let nvram = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin");

    let pwr = Output::new(p.PIN_23, Level::Low);
    let cs = Output::new(p.PIN_25, Level::High);
    let mut pio = Pio::new(p.PIO0, Irqs);
    let spi = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        DEFAULT_CLOCK_DIVIDER,
        pio.irq0,
        cs,
        p.PIN_24,
        p.PIN_29,
        dma::Channel::new(p.DMA_CH0, Irqs),
        dma::Channel::new(p.DMA_CH1, Irqs),
    );

    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let state = STATE.init(cyw43::State::new());
    let (net_device, mut control, runner) = cyw43::new(state, pwr, spi, fw, nvram).await;
    spawner.spawn(cyw43_task(runner).unwrap());

    control.init(clm).await;
    control
        .set_power_management(cyw43::PowerManagementMode::PowerSave)
        .await;

    // --- 네트워크 스택 (DHCP) ---
    let mut rng = RoscRng;
    let net_config = NetConfig::dhcpv4(Default::default());
    let seed = rng.next_u64();
    static RESOURCES: StaticCell<StackResources<5>> = StaticCell::new();
    let (stack, net_runner) = embassy_net::new(net_device, net_config, RESOURCES.init(StackResources::new()), seed);
    spawner.spawn(net_task(net_runner).unwrap());

    // --- WiFi: Control을 Mutex로 감싸서 메인 루프(LED)와 wifi_task(join)가 공유 ---
    static CONTROL: StaticCell<SharedControl> = StaticCell::new();
    let control: &'static SharedControl = CONTROL.init(Mutex::new(control));
    spawner.spawn(wifi_task(control, stack).unwrap());


    let mut uart_tx = UartTx::new_blocking(p.UART0, p.PIN_0, UartConfig::default());

    // --- 부저 (GP11 = PWM_SLICE5 채널B) ---
    let mut buzzer = Pwm::new_output_b(p.PWM_SLICE5, p.PIN_11, PwmConfig::default());

    // --- 키패드 ---
    let mut row_pins = [
        Output::new(p.PIN_20, Level::Low),
        Output::new(p.PIN_21, Level::Low),
        Output::new(p.PIN_22, Level::Low),
        Output::new(p.PIN_26, Level::Low),
    ];
    let col_pins = [
        Input::new(p.PIN_19, Pull::Down),
        Input::new(p.PIN_18, Pull::Down),
        Input::new(p.PIN_17, Pull::Down),
        Input::new(p.PIN_16, Pull::Down),
    ];

    let mut press_ts: Vec<u64, MAX_DIGITS> = Vec::new();
    let mut release_ts: Vec<u64, MAX_DIGITS> = Vec::new();
    let mut digits: Vec<u8, MAX_DIGITS> = Vec::new();

    let mut last_key: Option<char> = None;
    let mut candidate_key: Option<char> = None;
    let mut candidate_since: u64 = 0;
    let mut recording = false;

    loop {

        let scanned = scan_matrix(&mut row_pins, &col_pins).await;
        let now = Instant::now().as_millis();

        match scanned {
            Some(k) if candidate_key == Some(k) => {
                if last_key != Some(k) && now.wrapping_sub(candidate_since) >= DEBOUNCE_MS {
                    last_key = Some(k);
                    handle_key(
                        k,
                        candidate_since,
                        &mut recording,
                        &mut press_ts,
                        &mut digits,
                        control,
                        &mut uart_tx
                    )
                        .await;
                }
            }
            Some(k) => {
                candidate_key = Some(k);
                candidate_since = now;
            }
            None => {
                if let Some(k) = last_key {
                    if recording && k.is_ascii_digit() && !release_ts.is_full() {
                        let _ = release_ts.push(now);
                    }
                    if k == '#' && recording {
                        let outcome = send_and_reset(
                            &mut press_ts,
                            &mut release_ts,
                            &mut digits,
                            &mut uart_tx,
                        )
                            .await;
                        recording = false;
                        match outcome {
                            AuthOutcome::Success => {
                                defmt::info!("access granted");
                                control.lock().await.gpio_set(0, false).await;
                                play_success_tone(&mut buzzer).await;
                                log_event(stack, true, false, false, None).await;
                            }
                            AuthOutcome::WrongPin => {
                                defmt::warn!("PIN mismatch");
                                blink_anomaly(control).await;
                                play_fail_tone(&mut buzzer).await;
                                log_event(stack, false, true, false, None).await;
                            }
                            AuthOutcome::RhythmAnomaly(error) => {
                                defmt::warn!("cadence anomaly, reconstruction error = {}", error);
                                blink_anomaly(control).await;
                                play_fail_tone(&mut buzzer).await;
                                log_event(stack, false, false, true, Some(error)).await;
                            }
                            AuthOutcome::Empty => {
                                control.lock().await.gpio_set(0, false).await;
                            }
                        }
                    }
                }
                last_key = None;
                candidate_key = None;
            }
        }

        Timer::after(Duration::from_micros(200)).await;
    }
}

async fn handle_key(
    k: char,
    press_time: u64,
    recording: &mut bool,
    press_ts: &mut Vec<u64, MAX_DIGITS>,
    digits: &mut Vec<u8, MAX_DIGITS>,
    control: &'static SharedControl,
    uart_tx: &mut UartTx<'static, embassy_rp::uart::Blocking>,
) {
    match k {
        '*' => {
            press_ts.clear();
            digits.clear();
            *recording = true;
            control.lock().await.gpio_set(0, true).await;
            let _ = uart_tx.blocking_write(b"TEST\n");
        }
        '#' => {
            // release 시점에서 최종 처리 (메인 루프의 None 분기에서 처리됨)
        }
        c if c.is_ascii_digit() && *recording => {
            if !press_ts.is_full() {
                let _ = press_ts.push(press_time);
            }
            if !digits.is_full() {
                let _ = digits.push(c as u8 - b'0');
            }
        }
        _ => {
            // UNUSED 키 등은 무시
        }
    }
}

async fn send_and_reset(
    press_ts: &mut Vec<u64, MAX_DIGITS>,
    release_ts: &mut Vec<u64, MAX_DIGITS>,
    digits: &mut Vec<u8, MAX_DIGITS>,
    uart_tx: &mut UartTx<'static, embassy_rp::uart::Blocking>,
) -> AuthOutcome {
    let n = press_ts.len().min(release_ts.len());
    if n == 0 {
        press_ts.clear();
        release_ts.clear();
        digits.clear();
        return AuthOutcome::Empty;
    }

    let mut line: String<256> = String::new();
    let _ = write!(line, "{}", n);

    let mut dwells: Vec<u64, MAX_DIGITS> = Vec::new();
    for i in 0..n {
        let dwell = release_ts[i].wrapping_sub(press_ts[i]);
        let _ = dwells.push(dwell);
        let _ = write!(line, ",{}", dwell);
    }
    let mut intervals: Vec<u64, MAX_DIGITS> = Vec::new();
    for i in 1..n {
        let interval = press_ts[i].wrapping_sub(press_ts[i - 1]);
        let _ = intervals.push(interval);
        let _ = write!(line, ",{}", interval);
    }
    let _ = line.push('\n');
    let _ = uart_tx.blocking_write(line.as_bytes());

    // 등록된 PIN은 4자리 고정 — 자릿수부터 다르면 바로 오류 처리.
    let pin_ok = n == 4
        && digits.len() == 4
        && (0..4).all(|i| digits[i] == REGISTERED_PIN[i]);

    let outcome = if !pin_ok {
        AuthOutcome::WrongPin
    } else {
        let mut raw = [0f32; model::FEATURE_LEN];
        for i in 0..4 {
            raw[i] = dwells[i] as f32;
        }
        for i in 0..3 {
            raw[4 + i] = intervals[i] as f32;
        }
        let (anomalous, error) = model::is_anomalous(&raw);
        if anomalous {
            AuthOutcome::RhythmAnomaly(error)
        } else {
            AuthOutcome::Success
        }
    };

    press_ts.clear();
    release_ts.clear();
    digits.clear();
    outcome
}

async fn blink_anomaly(control: &'static SharedControl) {
    for _ in 0..3 {
        control.lock().await.gpio_set(0, true).await;
        Timer::after(Duration::from_millis(100)).await;
        control.lock().await.gpio_set(0, false).await;
        Timer::after(Duration::from_millis(100)).await;
    }
}

/// WiFi 연결 상태일 때만 이벤트를 (지금은 defmt 로그로) 남김.
/// TODO: embassy-net + HTTP 클라이언트로 실제 DB에 전송하도록 교체.
async fn log_event(
    stack: Stack<'static>,
    lock_unlocked: bool,
    wrong_pin: bool,
    wrong_rhythm: bool,
    error: Option<f32>,
) {
    if !WIFI_CONNECTED.load(Ordering::Relaxed) {
        return;
    }

    let mut body: String<128> = String::new();
    let _ = match error {
        Some(e) => write!(
            body,
            "{{\"lock_unlocked\":{},\"wrong_pin\":{},\"wrong_rhythm\":{},\"reconstruction_error\":{},\"retry_count\":0}}",
            lock_unlocked, wrong_pin, wrong_rhythm, e
        ),
        None => write!(
            body,
            "{{\"lock_unlocked\":{},\"wrong_pin\":{},\"wrong_rhythm\":{},\"reconstruction_error\":null,\"retry_count\":0}}",
            lock_unlocked, wrong_pin, wrong_rhythm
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

    if socket.connect((SERVER_ADDR, SERVER_PORT)).await.is_err() {
        defmt::warn!("db log: connect failed");
        return;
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
fn tone_config(freq_hz: u32) -> PwmConfig {
    let clock_freq_hz = embassy_rp::clocks::clk_sys_freq();
    let divider: u8 = 125;
    let top = (clock_freq_hz / (freq_hz * divider as u32)).saturating_sub(1) as u16;
    let mut c = PwmConfig::default();
    c.divider = divider.into();
    c.top = top;
    c.compare_b = top / 8; // 낮은 듀티비 = 조용한 음량
    c
}

async fn play_tone(buzzer: &mut Pwm<'static>, freq_hz: u32, duration_ms: u64) {
    let cfg = tone_config(freq_hz);
    buzzer.set_config(&cfg);
    Timer::after(Duration::from_millis(duration_ms)).await;
    let mut off = cfg.clone();
    off.compare_b = 0;
    buzzer.set_config(&off);
    Timer::after(Duration::from_millis(30)).await;
}

async fn play_success_tone(buzzer: &mut Pwm<'static>) {
    play_tone(buzzer, NOTE_C3_HZ, 120).await;
    play_tone(buzzer, NOTE_D3_HZ, 160).await;
}

async fn play_fail_tone(buzzer: &mut Pwm<'static>) {
    for _ in 0..3 {
        play_tone(buzzer, NOTE_C3_HZ, 90).await;
    }
}

async fn scan_matrix(
    row_pins: &mut [Output<'static>; ROWS],
    col_pins: &[Input<'static>; COLS],
) -> Option<char> {
    for (r, row) in row_pins.iter_mut().enumerate() {
        row.set_high();
        Timer::after(Duration::from_micros(5)).await;

        for (c, col) in col_pins.iter().enumerate() {
            if col.is_high() {
                row.set_low();
                let k = KEYMAP[r][c];
                if k == UNUSED {
                    return None;
                }
                return Some(k);
            }
        }
        row.set_low();
    }
    None
}