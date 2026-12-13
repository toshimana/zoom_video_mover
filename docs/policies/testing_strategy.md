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
