#!/usr/bin/env python3
"""학습된 모델을 정상/모방 샘플에 돌려서 임계값이 실제로 작동하는지 확인.

정상 샘플: 대부분 임계값 이하(=통과)여야 함
모방 샘플: 대부분 임계값 초과(=거부)여야 함
"""

import argparse
import glob
import os

import numpy as np
import torch

from train import CadenceAutoencoder, load_data, filter_majority_length, filter_implausible


def compute_errors(model, X_raw, mean, std):
    X_norm = ((X_raw - mean) / std).astype(np.float32)
    x = torch.from_numpy(X_norm).unsqueeze(1)
    model.eval()
    with torch.no_grad():
        out = model(x)
        err = ((out - x) ** 2).mean(dim=(1, 2))
    return err.numpy()


def report(name, errors, threshold, expect_pass):
    passed = errors <= threshold
    n_pass = int(passed.sum())
    n_total = len(errors)
    print(f"\n[{name}] {n_total}개 샘플, 오차 범위 {errors.min():.4f} ~ {errors.max():.4f}")
    print(f"  임계값({threshold:.4f}) 이하(통과): {n_pass}/{n_total}")
    for i, (e, p) in enumerate(zip(errors, passed)):
        mark = "통과" if p else "거부"
        flag = "" if p == expect_pass else "  <-- 예상과 다름"
        print(f"  #{i:2d} error={e:.4f} [{mark}]{flag}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--checkpoint", default="model_checkpoint.pt")
    parser.add_argument("--normal", default="normal_samples.csv")
    parser.add_argument(
        "--mimic-pattern",
        default="mimic_samples*.csv",
        help="모방 샘플 CSV 패턴. 사람별로 mimic_samples1.csv, mimic_samples2.csv "
             "식으로 나눠 저장하면 전부 자동으로 잡아서 개인별 + 합산 결과를 보여줌.",
    )
    args = parser.parse_args()

    ckpt = torch.load(args.checkpoint, weights_only=False)
    model = CadenceAutoencoder(ckpt["feature_len"], latent_dim=ckpt["latent_dim"])
    model.load_state_dict(ckpt["state_dict"])
    mean, std, threshold = ckpt["mean"], ckpt["std"], ckpt["threshold"]
    n_digits = ckpt["n_digits"]

    # 정상 샘플 전체 재평가 (학습에 안 쓰인 것 포함, 참고용)
    normal_rows = load_data(args.normal)
    _, normal_samples = filter_majority_length(normal_rows)
    X_normal = np.array(normal_samples, dtype=np.float32)
    X_normal = filter_implausible(X_normal)
    normal_errors = compute_errors(model, X_normal, mean, std)
    report("정상 샘플", normal_errors, threshold, expect_pass=True)

    # 모방 샘플 평가 — 패턴에 맞는 파일 전부 찾아서 사람별로 각각 + 합산
    mimic_files = sorted(glob.glob(args.mimic_pattern))
    if not mimic_files:
        print(f"\n{args.mimic_pattern}에 맞는 파일 없음 — 모방 샘플 수집 후 다시 실행하세요.")
        return

    all_errors = []
    for path in mimic_files:
        label = os.path.splitext(os.path.basename(path))[0]
        rows = load_data(path)
        samples = [v for n, v in rows if n == n_digits]
        if not samples:
            print(f"\n[{label}] digit_count={n_digits}짜리 샘플 없음, 건너뜀.")
            continue
        X = np.array(samples, dtype=np.float32)
        X = filter_implausible(X)
        errors = compute_errors(model, X, mean, std)
        report(label, errors, threshold, expect_pass=False)
        all_errors.extend(errors.tolist())

    if not all_errors:
        return

    all_errors = np.array(all_errors)
    false_accept = int((all_errors <= threshold).sum())
    print(f"\n=== 전체 합산 ({len(mimic_files)}개 파일, 총 {len(all_errors)}개 샘플) ===")
    print(f"오탐(false accept) 비율: {false_accept}/{len(all_errors)} "
          f"({100 * false_accept / len(all_errors):.0f}%) — 낮을수록 좋음")


if __name__ == "__main__":
    main()
