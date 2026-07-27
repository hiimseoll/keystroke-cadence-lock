
/*
    Author: hiimseoll
    Date: 2026.07.27.

 */

#![no_std]
#![no_main]

mod model;

use core::fmt::Write as _;
use cyw43::aligned_bytes;
use cyw43_pio::{DEFAULT_CLOCK_DIVIDER, PioSpi};
use embassy_executor::Spawner;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, PIO0};
use embassy_rp::pio::{InterruptHandler as PioInterruptHandler, Pio};
use embassy_rp::uart::{Config as UartConfig, UartTx};
use embassy_rp::{bind_interrupts, dma};
use embassy_time::{Duration, Instant, Timer};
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

#[embassy_executor::task]
async fn cyw43_task(
    runner: cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>, cyw43::Cyw43439>,
) -> ! {
    runner.run().await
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
    let (_net_device, mut control, runner) = cyw43::new(state, pwr, spi, fw, nvram).await;
    spawner.spawn(cyw43_task(runner).unwrap());

    control.init(clm).await;
    control
        .set_power_management(cyw43::PowerManagementMode::PowerSave)
        .await;

    let mut uart_tx = UartTx::new_blocking(p.UART0, p.PIN_0, UartConfig::default());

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
                        &mut control,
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
                        let verdict = send_and_reset(&mut press_ts, &mut release_ts, &mut uart_tx).await;
                        recording = false;
                        match verdict {
                            Some((true, error)) => {
                                defmt::warn!("cadence anomaly, reconstruction error = {}", error);
                                blink_anomaly(&mut control).await;
                            }
                            Some((false, error)) => {
                                defmt::info!("cadence ok, reconstruction error = {}", error);
                                control.gpio_set(0, false).await;
                            }
                            None => {
                                control.gpio_set(0, false).await;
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
    control: &mut cyw43::Control<'static>,
    uart_tx: &mut UartTx<'static, embassy_rp::uart::Blocking>,
) {
    match k {
        '*' => {
            press_ts.clear();
            *recording = true;
            control.gpio_set(0, true).await;
            let _ = uart_tx.blocking_write(b"TEST\n");
        }
        '#' => {
            // release 시점에서 최종 처리 (메인 루프의 None 분기에서 처리됨)
        }
        c if c.is_ascii_digit() && *recording => {
            if !press_ts.is_full() {
                let _ = press_ts.push(press_time);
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
    uart_tx: &mut UartTx<'static, embassy_rp::uart::Blocking>,
) -> Option<(bool, f32)> {
    let n = press_ts.len().min(release_ts.len());
    if n == 0 {
        press_ts.clear();
        release_ts.clear();
        return None;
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

    // 등록된 PIN은 4자리 고정(모델도 그 기준으로 학습됨) — 그 외 자릿수는 로깅만 하고 추론은 건너뜀.
    let verdict = if n == 4 {
        let mut raw = [0f32; model::FEATURE_LEN];
        for i in 0..4 {
            raw[i] = dwells[i] as f32;
        }
        for i in 0..3 {
            raw[4 + i] = intervals[i] as f32;
        }
        Some(model::is_anomalous(&raw))
    } else {
        None
    };

    press_ts.clear();
    release_ts.clear();
    verdict
}

async fn blink_anomaly(control: &mut cyw43::Control<'static>) {
    for _ in 0..3 {
        control.gpio_set(0, true).await;
        Timer::after(Duration::from_millis(100)).await;
        control.gpio_set(0, false).await;
        Timer::after(Duration::from_millis(100)).await;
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