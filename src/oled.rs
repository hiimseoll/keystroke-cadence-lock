
/*
   Author: hiimseoll
   Date: 2026.07.27.
*/

//! SSD1306 0.96인치 OLED. `Ssd1306<DI, ...>`가 인터페이스(DI) 타입에 대해 제네릭이라,
//! SPI/I2C 어느 쪽으로 연결하든 이 파일은 그대로 재사용된다 (버스 초기화와 interface
//! 생성 부분만 main.rs에서 바뀐다).

use core::fmt::Write as _;

use display_interface::DisplayError;
use embedded_graphics::mono_font::ascii::{FONT_10X20, FONT_4X6, FONT_7X13, FONT_9X15};
use embedded_graphics::mono_font::MonoTextStyle;
use embedded_graphics::pixelcolor::BinaryColor;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{Line, PrimitiveStyle};
use embedded_graphics::text::{Baseline, Text};
use heapless::String;
use ssd1306::mode::BufferedGraphicsMode;
use ssd1306::prelude::*;
use ssd1306::Ssd1306;

pub type Oled<DI> = Ssd1306<DI, DisplaySize128x64, BufferedGraphicsMode<DisplaySize128x64>>;

pub fn init_display<DI>(interface: DI) -> Result<Oled<DI>, DisplayError>
where
    DI: WriteOnlyDataCommand,
{
    let mut display = Ssd1306::new(interface, DisplaySize128x64, DisplayRotation::Rotate180)
        .into_buffered_graphics_mode();
    display.init()?;
    display.clear(BinaryColor::Off)?;
    display.set_brightness(Brightness::BRIGHTEST)?; // DIMMEST / DIM / NORMAL / BRIGHT / BRIGHTEST
    display.flush()?;
    Ok(display)
}

/// state(큰 글씨, 가운데) → retry/time 정보(가운데) → 구분선 → PIN 마스킹(아주 큰 글씨, 가운데).
/// `pin_len`이 0이면 PIN 영역은 비운다.
pub fn render_screen<DI>(
    display: &mut Oled<DI>,
    state_text: &str,
    right_label: &str,
    right_value: u8,
    wifi_connected: bool,
    pin_len: u8,
) -> Result<(), DisplayError>
where
    DI: WriteOnlyDataCommand,
{
    display.clear(BinaryColor::Off)?;

    // wifi 상태 (우측 상단, 작게, 연결됐을 때만)
    if wifi_connected {
        let wifi_style = MonoTextStyle::new(&FONT_4X6, BinaryColor::On);
        let text = "wifi ok";
        let x = 128 - text.len() as i32 * 4;
        Text::with_baseline(text, Point::new(x, 0), wifi_style, Baseline::Top).draw(display)?;
    }

    // state (가운데정렬, 큰 폰트)
    let state_style = MonoTextStyle::new(&FONT_9X15, BinaryColor::On);
    let state_x = (128 - state_text.len() as i32 * 9) / 2;
    Text::with_baseline(state_text, Point::new(state_x, 7), state_style, Baseline::Top).draw(display)?;

    // retry left / time left (가운데정렬)
    let mut info: String<20> = String::new();
    let _ = write!(info, "{}: {}", right_label, right_value);
    let info_style = MonoTextStyle::new(&FONT_7X13, BinaryColor::On);
    let info_x = (128 - info.len() as i32 * 7) / 2;
    Text::with_baseline(&info, Point::new(info_x, 24), info_style, Baseline::Top).draw(display)?;

    // 구분선 (상태 영역 / PIN 영역)
    let line_style = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    Line::new(Point::new(0, 38), Point::new(127, 38))
        .into_styled(line_style)
        .draw(display)?;

    // PIN 입력 (가운데정렬, 아주 큰 폰트)
    if pin_len > 0 {
        let mut stars: String<8> = String::new();
        for _ in 0..pin_len {
            let _ = stars.push('*');
        }
        let big_style = MonoTextStyle::new(&FONT_10X20, BinaryColor::On);
        let x = (128 - stars.len() as i32 * 10) / 2;
        Text::with_baseline(&stars, Point::new(x, 41), big_style, Baseline::Top).draw(display)?;
    }

    display.flush()
}