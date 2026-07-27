#!/usr/bin/env python3
"""Pico W에서 UART로 오는 키 입력 타이밍 데이터를 CSV로 로깅.

포맷: <자릿수>,<dwell1..N>,<interval1..N-1>
"""

import argparse
import csv
import datetime
import os
import sys

import serial

DEFAULT_PORT = "/dev/ttyUSB0"  # USB-시리얼 변환기 기준. 직결 UART면 /dev/ttyTHS1 등으로 변경
BAUD_RATE = 115200


def main():
    parser = argparse.ArgumentParser(description="Pico W 키 입력 타이밍 로거")
    parser.add_argument("--port", default=DEFAULT_PORT)
    parser.add_argument("--baud", type=int, default=BAUD_RATE)
    parser.add_argument("--out", default="normal_samples.csv", help="출력 CSV 경로")
    args = parser.parse_args()

    file_exists = os.path.exists(args.out)

    with serial.Serial(args.port, args.baud, timeout=None) as ser, \
         open(args.out, "a", newline="") as f:
        writer = csv.writer(f)
        if not file_exists:
            writer.writerow(["timestamp", "digit_count", "values"])
            f.flush()

        print(f"Listening on {args.port} @ {args.baud} baud. Ctrl+C to stop.")
        while True:
            try:
                line = ser.readline().decode("utf-8", errors="ignore").strip()
            except serial.SerialException as e:
                print(f"Serial error: {e}", file=sys.stderr)
                break

            if not line:
                continue

            fields = line.split(",")
            try:
                n = int(fields[0])
                values = [int(x) for x in fields[1:]]
            except (ValueError, IndexError):
                print(f"malformed line 무시: {line!r}")
                continue

            if n <= 0 or len(values) != 2 * n - 1:
                print(f"필드 개수 불일치({n}자리인데 값 {len(values)}개), 무시: {line!r}")
                continue

            timestamp = datetime.datetime.now().isoformat(timespec="seconds")
            writer.writerow([timestamp, n] + values)
            f.flush()
            print(f"[{timestamp}] digits={n} values={values}")


if __name__ == "__main__":
    main()
