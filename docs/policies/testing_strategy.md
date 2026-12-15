# テスト戦略 - Zoom Video Mover

**適用範囲**: 全テストコード（`tests/*` と `src/**` 内の `#[cfg(test)]`）

## テストピラミッド

```
       ┌─────────────────┐
       │  Manual Tests    │ ← 最小限
       └─────────────────┘
     ┌─────────────────────┐
     │    E2E / Integration │ ← 少数・重要シナリオ
     └─────────────────────┘
   ┌─────────────────────────┐
   │   Unit / Property-based  │ ← 大多数・高速実行
   └─────────────────────────┘
```

## Property-basedテスト（基盤品質保証）

重要な純粋関数（ファイル名生成・サニタイズ、トークン検証など）に対するproptestによる自動検証。

### 使用フレームワーク
- **`proptest`**: Property-basedテスト（dev-dependency）
- **`tempfile` / `wiremock` / `mockall`**: ファイル・HTTP・サービスのテストダブル（`mockall` は `test-support` フィーチャ）

### テスト対象プロパティ
1. **ラウンドトリップ**: シリアライゼーション→デシリアライゼーションの可逆性
2. **不変条件**: データ構造の整合性
3. **入力範囲**: 有効な入力範囲での動作保証
4. **境界条件**: エッジケースでの適切な動作
5. **冪等性**: 同じ操作を複数回実行しても結果が同じ

### 基本パターン

```rust
use proptest::prelude::*;
use zoom_video_mover_lib::sanitize_filename;

proptest! {
    #[test]
    fn sanitize_filename_properties(input in ".+") {
        let sanitized = sanitize_filename(&input);
        prop_assert!(!sanitized.is_empty());
        prop_assert!(sanitized.len() <= 200);
        prop_assert!(!sanitized.contains('/'));
    }
}
```

実例は `tests/property_tests_extended.rs`、`tests/property_tests_integration.rs`、`tests/integration_tests.rs` を参照してください。

### 事前条件・事後条件・不変条件の検証

```rust
proptest! {
    #[test]
    fn function_postconditions(input in arb_input()) {
        let result = function_under_test(input).unwrap();
        prop_assert!(!result.is_empty());               // 事後条件
        let result2 = function_under_test(input.clone()).unwrap();
        prop_assert_eq!(result, result2);                // 冪等性
    }
}
```

### 実行コマンド

```bash
cargo test --all-features                          # 全テスト（GUIテスト・Propertyテスト含む）
cargo test --all-features --test property_tests_extended   # Propertyテストのファイル単位
PROPTEST_CASES=1000 cargo test --all-features      # ケース数を環境変数で指定（ProptestConfigで固定していないテスト）
cargo test --all-features filename_sanitize        # 名前の一部で絞り込み
```

`tests/gui_tests.rs` は `test-support` フィーチャが必須のため、`--all-features` を付けないと実行されません。

### 設定

```rust
proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1000,
        max_shrink_iters: 1000,
        timeout: 5000,
        ..ProptestConfig::default()
    })]
    // テスト関数
}
```

## Lean の形式モデルとの照合テスト

入出力を伴わない計算と状態遷移について、Lean 4 のモデル（`formal/`）で性質を証明し、モデルが計算した入出力の表（`formal/vectors/*.tsv`）と実装が一致することを Rust のテストで確かめます。対象・定理・限界は [formal/README.md](../../formal/README.md) を参照してください。

表は `include_str!` でコンパイル時に埋め込むので、`cargo test` に Lean は不要です。

### テストの種類と置き場所

| 種類 | 名前の規則 | 置き場所 |
|---|---|---|
| 照合テスト（公開関数） | `*_matches_lean_model`、`*_match_lean_model` | `tests/lean_conformance.rs` |
| 照合テスト（非公開関数） | `*_matches_lean_model` | 各モジュールの `#[cfg(test)]`（`src/components/download.rs`、`src/services_impl.rs`、`src/gui/state.rs`） |
| 照合テスト（GUI の状態機械） | `app_trace_*` | `tests/gui_tests/app_trace_tests.rs` |
| 反例の回帰テスト | `fixed_*` | `tests/lean_findings.rs`、`src/services_impl.rs`、`src/gui/config_io.rs` |

### 規則

- 表は手で編集しません。モデルを変えたら `cd formal && lake exe vectors` で作り直してコミットします（CI の `lean` ジョブが、作り直した表とコミット済みの表の差を検査します）。
- 照合テストが失敗したら、まずモデルの誤りとして調べます。ただし GUI の状態機械（`app_trace.tsv`）は、Lean の設計（`formal/ZvmSpec/AppDesign.lean` の `dstep` と、`formal/ZvmSpec/AppState.lean` の `enabled`）が仕様なので、まず実装の誤りとして調べます。
- 実装が doc コメントの契約に反しているのを見つけたら、モデルは実装どおりにし、契約のほうを反例として `formal/README.md` に記録して、現在の挙動をそのまま assert する再現テスト（`finding_*_reproduces`）を足します。
- 挙動を直したら、再現テストを「期待する挙動」の assert に書き換え、名前を `fixed_*` にします（回帰テスト）。2026-12-15 の時点で、見つかった反例 11 件はすべて直してあり、`finding_*_reproduces` という名前のテストは残っていません。

### 実行コマンド

```bash
cargo test --all-features --test lean_conformance      # 公開関数の照合（6 件）
cargo test --all-features --lib matches_lean_model      # 非公開関数の照合（4 件）
cargo test --all-features --test gui_tests app_trace    # GUI の状態機械の照合（4 件）
cargo test --all-features --test lean_findings          # 反例の回帰テスト（9 件。うち 3 件は test-support フィーチャが必要）
cargo test --all-features --lib fixed_                  # 非公開の関数に触れる回帰テスト（2 件）
```

## 日時・日付の検証規約

### 必須要件
- 実際に存在する日付のみを生成・受け入れる
- `chrono::NaiveDate`を使用した日付検証
- `YYYY-MM-DD`形式（ISO 8601準拠）

日付を生成するproptestを書く場合は、`NaiveDate::from_ymd_opt` で実在確認を行い、月ごとの日数・うるう年を考慮すること（現状、日付生成専用のproptestは存在しません）。

## 品質保証指標

- **テスト成功率**: 100%（`cargo test --all-features`）
- **Propertyテストのケース数**: `property_tests_extended.rs` は1000ケース、それ以外はproptestの既定値（256）または `PROPTEST_CASES`
- **境界値検証**: マルチバイト文字の切り詰め・ファイル名衝突・Windows予約名などを回帰テストで確認
- **形式モデルとの照合**: `formal/vectors/` の全表（11 表）が実装と一致し、表を作り直しても差分が出ない
