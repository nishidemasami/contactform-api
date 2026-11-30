//! # HTTPルーティング・エラー応答決定コア（形式検証対象）
//!
//! Presentation層における純粋なプロトコル決定ロジック（HTTPルーティングおよび
//! エラーからHTTPステータスコード・公開メッセージへのサニタイズ変換）を、
//! AWS SDK・Tokio・SeaORM等の外部クレートから完全に独立した Verified Core として提供する。
//!
//! ## SSoT（Single Source of Truth）と型安全な列挙型設計
//!
//! - HTTPメソッド名（`OPTIONS`, `POST`, `GET`）およびAPIパス（`INQUIRY_PATH`, `INQUIRIES_PATH`）は
//!   単一の `&[u8]` スライス定数として定義し、実行時比較と Verus 仕様関数の双方で共有する（`seq![...]` の二重管理を排除）。
//! - 既知メソッド・既知パスを `HttpMethod`・`ApiPath` 列挙型へパースしたうえで `decide_route` により網羅的に分岐することで、
//!   エンドポイントやメソッド追加時の分岐漏れをコンパイラと形式検証の双方で検出できる。
//!
//! ## 形式検証（Verus + Kani）と保証スコープ
//!
//! | ツール | 主な証明内容 |
//! |---|---|
//! | **Verus**（`--no-cheating`） | SSoT定数に基づく `HttpMethod` / `ApiPath` 双方向仕様一致、Lambda到達リクエストにおける任意長 `(method, path)` のルーティング全域性（既知パスの `OPTIONS` `204`・未知パスの `404`・単数/複数パス混同不在）、HTTPステータス境界、インフラ詳細エラーの非漏洩（不可識別性） |
//! | **Kani** | `bytes_eq` と標準スライス比較の一致、`HttpMethod` / `ApiPath` のラウンドトリップ同値性、`route_method_and_path` と標準文字列パターンマッチの同値性、公開エラーメッセージ文字列の検証 |
//!
//! > **デプロイ環境の境界に関する注記**:
//! > AWS本番/ステージング環境（`api/template.yaml` の `AWS::Serverless::HttpApi`）では `CorsConfiguration` が有効であるため、
//! > CORSプリフライト条件を満たす `OPTIONS` リクエストは未知パスを含め **API Gatewayエッジで自動応答** され、Lambdaハンドラーには到達しない。
//! > 本モジュールの `OPTIONS` → `204` / 未知パス → `404` の形式的保証は、`sam local`・直接呼び出し・非プリフライト `OPTIONS` 等、
//! > **Lambdaハンドラーに到達して処理されるリクエスト** を対象スコープとする。
//!
//! ## フロー
//!
//! ```text
//! `router::route`
//!   └─▶ `route_method_and_path` / `route_bytes`（Verus + Kani 検証済）
//!         ├─▶ `parse_http_method` → `Option<HttpMethod>`（SSoT定数 `OPTIONS` / `POST` / `GET`）
//!         ├─▶ `parse_api_path`    → `Option<ApiPath>`（SSoT定数 `INQUIRY_PATH` / `INQUIRIES_PATH`）
//!         └─▶ `decide_route`      → `Route`
//!
//! `inquiry_handler::handler` / `create_inquiry`
//!   ├─▶ `static_route_status_code`（Verus + Kani 検証済）
//!   └─▶ `decide_public_error`（Verus + Kani 検証済：インフラエラーを500へ秘匿化）
//! ```

#![cfg_attr(any(kani, verus_keep_ghost), no_std)]
#![cfg_attr(kani, allow(unexpected_cfgs))]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// 単一のバイト文字列リテラル（SSoT）から、実行時スライス定数（`const NAME: &[u8] = b"...";`）と
/// Verus 検証用の仕様関数（`Seq<u8>`）を一括定義する内部マクロ。
///
/// Verus では配列参照 `&[u8; N]` からスライス `&[u8]` への型強制（`array_as_slice`）が
/// `exec` モード限定であるため、通常のスライス定数をそのまま `spec` 文脈で評価できない。
/// 本マクロによりリテラルの二重記述（`seq![...]` の手書き）を排除し SSoT を保証する。
macro_rules! define_ssot_byte_consts {
    ($(
        $(#[$meta:meta])*
        $vis:vis const $name:ident: &[u8] = $lit:literal => $spec_fn:ident;
    )+) => {
        $(
            $(#[$meta])*
            #[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(
                ensures
                    $name@ == $spec_fn(),
            ))]
            $vis const $name: &[u8] = $lit;

            #[cfg(verus_keep_ghost)]
            verus! {
                #[doc = concat!("`", stringify!($name), "` のバイト列仕様（SSoT定数から導出）")]
                pub open spec fn $spec_fn() -> Seq<u8> {
                    $lit@
                }
            }
        )+
    };
}

/// JSONリクエストボディの最大許容バイト数（64 KiB）
///
/// ドメイン上限（氏名100文字 + メール254文字 + 本文5,000文字 = 最大約21KB UTF-8 + JSONエスケープ）に
/// 対して十分な余裕を持ちつつ、128MB Lambdaでの過大ペイロード解析によるメモリ圧迫を防ぐ。
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec)]
pub const MAX_REQUEST_BODY_BYTES: usize = 65_536;

define_ssot_byte_consts! {
    /// HTTP `OPTIONS` メソッドのバイト列定数（SSoT）
    pub const OPTIONS: &[u8] = b"OPTIONS" => options_method_spec;

    /// HTTP `POST` メソッドのバイト列定数（SSoT）
    pub const POST: &[u8] = b"POST" => post_method_spec;

    /// HTTP `GET` メソッドのバイト列定数（SSoT）
    pub const GET: &[u8] = b"GET" => get_method_spec;

    /// 問い合わせ作成エンドポイント `"/api/v1/inquiry"` のパス定数（SSoT）
    pub const INQUIRY_PATH: &[u8] = b"/api/v1/inquiry" => inquiry_path_spec;

    /// 問い合わせ一覧エンドポイント `"/api/v1/inquiries"` のパス定数（SSoT）
    pub const INQUIRIES_PATH: &[u8] = b"/api/v1/inquiries" => inquiries_path_spec;
}

/// ルーティング判定で識別する既知のHTTPメソッド
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    /// `OPTIONS`（CORSプリフライト等）
    Options,
    /// `POST`（リソース作成）
    Post,
    /// `GET`（リソース取得）
    Get,
}

/// 未対応または未知のHTTPメソッドを表す変換エラー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownHttpMethod;

/// ルーティング判定で識別する既知のAPIパス
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiPath {
    /// `"/api/v1/inquiry"`（単数：問い合わせ作成エンドポイント）
    Inquiry,
    /// `"/api/v1/inquiries"`（複数：問い合わせ一覧エンドポイント）
    Inquiries,
}

/// 未定義のAPIパスを表す変換エラー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownApiPath;

/// ルート定義
///
/// | バリアント | 説明 |
/// |---|---|
/// | `Options` | 既知APIパスに対する `OPTIONS`（CORSプリフライト・204 No Content） |
/// | `CreateInquiry` | `POST /api/v1/inquiry` |
/// | `FindInquiries` | `GET /api/v1/inquiries` |
/// | `NotFound` | 未定義パス（404 Not Found） |
/// | `MethodNotAllowed` | 既知APIパスに対する未許可メソッド（405 Method Not Allowed） |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// OPTIONS（既知パスへのCORSプリフライト・204 No Content）
    Options,
    /// POST /api/v1/inquiry - 問い合わせ作成
    CreateInquiry,
    /// GET /api/v1/inquiries - 問い合わせ一覧（未実装）
    FindInquiries,
    /// 404 Not Found
    NotFound,
    /// 405 Method Not Allowed
    MethodNotAllowed,
}

/// ユースケース失敗時の上位エラー分類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsecaseErrorCategory {
    /// ドメインバリデーションエラー（400）
    DomainValidation,
    /// 重複エラー（409）
    DuplicateConflict,
    /// リポジトリ内部エラー：NotFound / Infrastructure / CorruptedData（500へ秘匿化）
    RepositoryInternal,
}

/// リポジトリ層エラー種別（内部詳細漏洩防止の証明用モデル）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepositoryFailureKind {
    /// 重複エラー
    Duplicate,
    /// 見つからないエラー
    NotFound,
    /// インフラ障害エラー
    Infrastructure,
    /// 保存データ破損エラー
    CorruptedData,
}

/// クライアントへ返却可能なサニタイズ済みエラーメッセージ種別
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicErrorMessage {
    /// `"invalid request"`
    InvalidRequest,
    /// `"inquiry already exists"`
    InquiryAlreadyExists,
    /// `"internal server error"`
    InternalServerError,
}

impl PublicErrorMessage {
    /// サニタイズ済みの固定エラーメッセージ文字列を返す
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid request",
            Self::InquiryAlreadyExists => "inquiry already exists",
            Self::InternalServerError => "internal server error",
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {

#[verifier::external_type_specification]
pub struct ExHttpMethod(HttpMethod);

#[verifier::external_type_specification]
pub struct ExApiPath(ApiPath);

#[verifier::external_type_specification]
pub struct ExRoute(Route);

#[verifier::external_type_specification]
pub struct ExUsecaseErrorCategory(UsecaseErrorCategory);

#[verifier::external_type_specification]
pub struct ExRepositoryFailureKind(RepositoryFailureKind);

#[verifier::external_type_specification]
pub struct ExPublicErrorMessage(PublicErrorMessage);

/// `HttpMethod` に対応するバイト列仕様
pub open spec fn http_method_bytes_spec(method: HttpMethod) -> Seq<u8> {
    match method {
        HttpMethod::Options => options_method_spec(),
        HttpMethod::Post => post_method_spec(),
        HttpMethod::Get => get_method_spec(),
    }
}

/// `ApiPath` に対応するバイト列仕様
pub open spec fn api_path_bytes_spec(path: ApiPath) -> Seq<u8> {
    match path {
        ApiPath::Inquiry => inquiry_path_spec(),
        ApiPath::Inquiries => inquiries_path_spec(),
    }
}

/// 既知のAPIパスであるかの仕様
pub open spec fn is_known_api_path_spec(path: Seq<u8>) -> bool {
    path == inquiry_path_spec() || path == inquiries_path_spec()
}

/// パース済み `(Option<HttpMethod>, Option<ApiPath>)` に対するルーティング決定仕様
pub open spec fn decide_route_spec(method: Option<HttpMethod>, path: Option<ApiPath>) -> Route {
    match (path, method) {
        (None, _) => Route::NotFound,
        (Some(_), Some(HttpMethod::Options)) => Route::Options,
        (Some(ApiPath::Inquiry), Some(HttpMethod::Post)) => Route::CreateInquiry,
        (Some(ApiPath::Inquiries), Some(HttpMethod::Get)) => Route::FindInquiries,
        (Some(ApiPath::Inquiry), _) | (Some(ApiPath::Inquiries), _) => Route::MethodNotAllowed,
    }
}

/// 許可されたHTTPステータスコード集合の仕様
pub open spec fn is_allowed_http_status_spec(status: i64) -> bool {
    status == 201
        || status == 204
        || status == 400
        || status == 404
        || status == 405
        || status == 409
        || status == 500
        || status == 501
}

/// 内部リポジトリエラー（外部へ詳細を漏洩してはならない分類）の仕様
pub open spec fn is_sensitive_repository_failure_spec(kind: RepositoryFailureKind) -> bool {
    match kind {
        RepositoryFailureKind::Duplicate => false,
        RepositoryFailureKind::NotFound => true,
        RepositoryFailureKind::Infrastructure => true,
        RepositoryFailureKind::CorruptedData => true,
    }
}

/// リポジトリ失敗種別の正規化仕様
pub open spec fn classify_repository_failure_spec(kind: RepositoryFailureKind) -> UsecaseErrorCategory {
    match kind {
        RepositoryFailureKind::Duplicate => UsecaseErrorCategory::DuplicateConflict,
        RepositoryFailureKind::NotFound => UsecaseErrorCategory::RepositoryInternal,
        RepositoryFailureKind::Infrastructure => UsecaseErrorCategory::RepositoryInternal,
        RepositoryFailureKind::CorruptedData => UsecaseErrorCategory::RepositoryInternal,
    }
}

/// 公開エラー応答決定の仕様
pub open spec fn decide_public_error_spec(category: UsecaseErrorCategory) -> (i64, PublicErrorMessage) {
    match category {
        UsecaseErrorCategory::DomainValidation => (400i64, PublicErrorMessage::InvalidRequest),
        UsecaseErrorCategory::DuplicateConflict => (409i64, PublicErrorMessage::InquiryAlreadyExists),
        UsecaseErrorCategory::RepositoryInternal => (500i64, PublicErrorMessage::InternalServerError),
    }
}

}

impl HttpMethod {
    /// 対応するHTTPメソッド名のバイトスライス定数（SSoT）を返す
    #[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
        ensures
            res@ == http_method_bytes_spec(self),
    ))]
    pub const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Options => OPTIONS,
            Self::Post => POST,
            Self::Get => GET,
        }
    }
}

impl From<HttpMethod> for &'static [u8] {
    fn from(method: HttpMethod) -> Self {
        method.as_bytes()
    }
}

impl core::convert::TryFrom<&[u8]> for HttpMethod {
    type Error = UnknownHttpMethod;

    fn try_from(value: &[u8]) -> Result<Self, Self::Error> {
        parse_http_method(value).ok_or(UnknownHttpMethod)
    }
}

impl core::convert::TryFrom<&str> for HttpMethod {
    type Error = UnknownHttpMethod;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        parse_http_method(value.as_bytes()).ok_or(UnknownHttpMethod)
    }
}

impl ApiPath {
    /// 対応するAPIパスのバイトスライス定数（SSoT）を返す
    #[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
        ensures
            res@ == api_path_bytes_spec(self),
    ))]
    pub const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Inquiry => INQUIRY_PATH,
            Self::Inquiries => INQUIRIES_PATH,
        }
    }
}

impl From<ApiPath> for &'static [u8] {
    fn from(path: ApiPath) -> Self {
        path.as_bytes()
    }
}

impl core::convert::TryFrom<&[u8]> for ApiPath {
    type Error = UnknownApiPath;

    fn try_from(value: &[u8]) -> Result<Self, Self::Error> {
        parse_api_path(value).ok_or(UnknownApiPath)
    }
}

impl core::convert::TryFrom<&str> for ApiPath {
    type Error = UnknownApiPath;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        parse_api_path(value.as_bytes()).ok_or(UnknownApiPath)
    }
}

/// 2つのバイトスライスが完全に等しいか判定する
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        res <==> (lhs@ == rhs@),
))]
pub fn bytes_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    if lhs.len() != rhs.len() {
        return false;
    }

    let mut index: usize = 0;
    while index < lhs.len() {
        #[cfg(verus_keep_ghost)]
        verus_builtin_macros::verus_proof_expr!({
            invariant([
                lhs.len() == rhs.len(),
                0 <= index <= lhs.len(),
                forall|k: int| 0 <= k < index ==> lhs@[k] == rhs@[k],
            ]);
            decreases(lhs.len() - index);
        });

        if lhs[index] != rhs[index] {
            return false;
        }
        index += 1;
    }

    #[cfg(verus_keep_ghost)]
    verus_builtin_macros::verus_proof_expr!({
        proof! {
            assert(lhs@ =~= rhs@);
        }
    });

    true
}

/// バイトスライスから既知の [`HttpMethod`] を識別する
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        forall|m: HttpMethod|
            (res == Some(m)) <==> (method@ == #[trigger] http_method_bytes_spec(m)),
        (res == Some(HttpMethod::Options)) <==> (method@ == options_method_spec()),
        (res == Some(HttpMethod::Post)) <==> (method@ == post_method_spec()),
        (res == Some(HttpMethod::Get)) <==> (method@ == get_method_spec()),
        res.is_none() <==> (
            method@ != options_method_spec()
                && method@ != post_method_spec()
                && method@ != get_method_spec()
        ),
))]
pub fn parse_http_method(method: &[u8]) -> Option<HttpMethod> {
    #[cfg(verus_keep_ghost)]
    verus_builtin_macros::verus_proof_expr!({
        proof! {
            lemma_http_methods_distinct();
        }
    });

    if bytes_eq(method, HttpMethod::Options.as_bytes()) {
        Some(HttpMethod::Options)
    } else if bytes_eq(method, HttpMethod::Post.as_bytes()) {
        Some(HttpMethod::Post)
    } else if bytes_eq(method, HttpMethod::Get.as_bytes()) {
        Some(HttpMethod::Get)
    } else {
        None
    }
}

/// バイトスライスから既知の [`ApiPath`] を識別する
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        forall|p: ApiPath|
            (res == Some(p)) <==> (path@ == #[trigger] api_path_bytes_spec(p)),
        (res == Some(ApiPath::Inquiry)) <==> (path@ == inquiry_path_spec()),
        (res == Some(ApiPath::Inquiries)) <==> (path@ == inquiries_path_spec()),
        res.is_none() <==> !is_known_api_path_spec(path@),
))]
pub fn parse_api_path(path: &[u8]) -> Option<ApiPath> {
    #[cfg(verus_keep_ghost)]
    verus_builtin_macros::verus_proof_expr!({
        proof! {
            lemma_inquiry_paths_distinct();
        }
    });

    if bytes_eq(path, ApiPath::Inquiry.as_bytes()) {
        Some(ApiPath::Inquiry)
    } else if bytes_eq(path, ApiPath::Inquiries.as_bytes()) {
        Some(ApiPath::Inquiries)
    } else {
        None
    }
}

/// パース済みの [`HttpMethod`] と [`ApiPath`] の組合せからルートを純粋決定する
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        res == decide_route_spec(method, path),
        res == Route::NotFound <==> path.is_none(),
        res == Route::Options <==> (path.is_some() && method == Some(HttpMethod::Options)),
        res == Route::CreateInquiry
            <==> (path == Some(ApiPath::Inquiry) && method == Some(HttpMethod::Post)),
        res == Route::FindInquiries
            <==> (path == Some(ApiPath::Inquiries) && method == Some(HttpMethod::Get)),
        res == Route::MethodNotAllowed <==> (
            method != Some(HttpMethod::Options)
                && (
                    (path == Some(ApiPath::Inquiry) && method != Some(HttpMethod::Post))
                        || (path == Some(ApiPath::Inquiries) && method != Some(HttpMethod::Get))
                )
        ),
))]
pub const fn decide_route(method: Option<HttpMethod>, path: Option<ApiPath>) -> Route {
    match (path, method) {
        (None, _) => Route::NotFound,
        (Some(ApiPath::Inquiry | ApiPath::Inquiries), Some(HttpMethod::Options)) => Route::Options,
        (Some(ApiPath::Inquiry), Some(HttpMethod::Post)) => Route::CreateInquiry,
        (Some(ApiPath::Inquiries), Some(HttpMethod::Get)) => Route::FindInquiries,
        (Some(ApiPath::Inquiry | ApiPath::Inquiries), _) => Route::MethodNotAllowed,
    }
}

/// HTTPメソッドとパスのバイト列からルートを決定する（Lambdaハンドラー到達リクエスト対象）
///
/// ## 優先順位と不変条件（RFC 9110 準拠・Lambdaハンドラー内）
///
/// 1. 未定義パス（`/api/v1/inquiry`・`/api/v1/inquiries` 以外）はメソッドによらず常に `Route::NotFound`（404）
/// 2. 既知APIパスに対する `OPTIONS` は常に `Route::Options`（204 No Content）
/// 3. `POST /api/v1/inquiry` のみ `Route::CreateInquiry`
/// 4. `GET /api/v1/inquiries` のみ `Route::FindInquiries`（501）
/// 5. 既知APIパスに対する上記以外のメソッドは `Route::MethodNotAllowed`（405）
///
/// ※AWS API Gateway HTTP API（`CorsConfiguration` 有効時）では、CORSプリフライト `OPTIONS` は
/// エッジで自動応答されるため、上記1・2の `OPTIONS` 判定はLambdaへ転送されたリクエスト（`sam local` や非プリフライト `OPTIONS` 等）に対して適用される。
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        res == Route::NotFound <==> !is_known_api_path_spec(path@),
        res == Route::Options
            <==> (is_known_api_path_spec(path@) && method@ == options_method_spec()),
        res == Route::CreateInquiry
            <==> (path@ == inquiry_path_spec() && method@ == post_method_spec()),
        res == Route::FindInquiries
            <==> (path@ == inquiries_path_spec() && method@ == get_method_spec()),
        res == Route::MethodNotAllowed <==> (
            method@ != options_method_spec()
                && (
                    (path@ == inquiry_path_spec() && method@ != post_method_spec())
                        || (path@ == inquiries_path_spec() && method@ != get_method_spec())
                )
        ),
))]
pub fn route_bytes(method: &[u8], path: &[u8]) -> Route {
    let parsed_method: Option<HttpMethod> = parse_http_method(method);
    let parsed_path: Option<ApiPath> = parse_api_path(path);
    decide_route(parsed_method, parsed_path)
}

/// HTTPメソッドとパス文字列からルートを決定する
pub fn route_method_and_path(method: &str, path: &str) -> Route {
    route_bytes(method.as_bytes(), path.as_bytes())
}

/// 静的ルート（ユースケース実行を伴わないルート）のHTTPステータスコードを返す
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        route == Route::CreateInquiry <==> res.is_none(),
        route == Route::Options <==> (res == Some(204i64)),
        route == Route::FindInquiries <==> (res == Some(501i64)),
        route == Route::NotFound <==> (res == Some(404i64)),
        route == Route::MethodNotAllowed <==> (res == Some(405i64)),
        match res {
            Some(code) => is_allowed_http_status_spec(code),
            None => true,
        },
))]
pub const fn static_route_status_code(route: Route) -> Option<i64> {
    match route {
        Route::CreateInquiry => None,
        Route::Options => Some(204),
        Route::FindInquiries => Some(501),
        Route::NotFound => Some(404),
        Route::MethodNotAllowed => Some(405),
    }
}

/// JSONデシリアライズ前にリクエストボディを受け入れ可能か判定する
///
/// - Base64エンコードされたバイナリボディは不可
/// - 64 KiB（`MAX_REQUEST_BODY_BYTES`）を超える過大ペイロードは不可
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        res <==> (!is_base64_encoded && byte_len <= MAX_REQUEST_BODY_BYTES),
))]
pub const fn is_request_body_acceptable(byte_len: usize, is_base64_encoded: bool) -> bool {
    !is_base64_encoded && byte_len <= MAX_REQUEST_BODY_BYTES
}

/// リポジトリ失敗種別をユースケースエラー分類へ正規化する
///
/// `NotFound` / `Infrastructure` / `CorruptedData` はすべて単一の
/// `UsecaseErrorCategory::RepositoryInternal` に畳み込み、内部状態を外部へ識別させない。
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        res == classify_repository_failure_spec(kind),
        kind == RepositoryFailureKind::Duplicate
            <==> (res == UsecaseErrorCategory::DuplicateConflict),
        is_sensitive_repository_failure_spec(kind)
            <==> (res == UsecaseErrorCategory::RepositoryInternal),
))]
pub const fn classify_repository_failure(kind: RepositoryFailureKind) -> UsecaseErrorCategory {
    match kind {
        RepositoryFailureKind::Duplicate => UsecaseErrorCategory::DuplicateConflict,
        RepositoryFailureKind::NotFound
        | RepositoryFailureKind::Infrastructure
        | RepositoryFailureKind::CorruptedData => UsecaseErrorCategory::RepositoryInternal,
    }
}

/// エラー分類からクライアント返却用の `(HTTPステータスコード, サニタイズ済みメッセージ種別)` を決定する
#[cfg_attr(verus_keep_ghost, verus_builtin_macros::verus_spec(res =>
    ensures
        res == decide_public_error_spec(category),
        is_allowed_http_status_spec(res.0),
        400 <= res.0 && res.0 <= 599,
        category == UsecaseErrorCategory::DomainValidation
            <==> (res.0 == 400 && res.1 == PublicErrorMessage::InvalidRequest),
        category == UsecaseErrorCategory::DuplicateConflict
            <==> (res.0 == 409 && res.1 == PublicErrorMessage::InquiryAlreadyExists),
        category == UsecaseErrorCategory::RepositoryInternal
            <==> (res.0 == 500 && res.1 == PublicErrorMessage::InternalServerError),
))]
pub const fn decide_public_error(category: UsecaseErrorCategory) -> (i64, PublicErrorMessage) {
    match category {
        UsecaseErrorCategory::DomainValidation => (400, PublicErrorMessage::InvalidRequest),
        UsecaseErrorCategory::DuplicateConflict => (409, PublicErrorMessage::InquiryAlreadyExists),
        UsecaseErrorCategory::RepositoryInternal => (500, PublicErrorMessage::InternalServerError),
    }
}

#[cfg(verus_keep_ghost)]
verus! {

/// 補題: 既知HTTPメソッド3種（`OPTIONS`: 7バイト、`POST`: 4バイト、`GET`: 3バイト）は決して混同されない
pub proof fn lemma_http_methods_distinct()
    ensures
        options_method_spec() != post_method_spec(),
        options_method_spec() != get_method_spec(),
        post_method_spec() != get_method_spec(),
{
    assert(options_method_spec().len() == 7);
    assert(post_method_spec().len() == 4);
    assert(get_method_spec().len() == 3);
}

/// 補題: 単数形 `/api/v1/inquiry`（15バイト）と複数形 `/api/v1/inquiries`（17バイト）は決して混同されない
pub proof fn lemma_inquiry_paths_distinct()
    ensures
        inquiry_path_spec() != inquiries_path_spec(),
{
    assert(inquiry_path_spec().len() == 15);
    assert(inquiries_path_spec().len() == 17);
}

/// 補題: 64 KiB のリクエストボディ上限は、有効な全フィールド（氏名100文字 + メール254文字 + 本文5,000文字）の
/// 最大 UTF-8 バイト長（4バイト/文字換算）に対して3倍以上の余裕を持つ
pub proof fn lemma_body_limit_accommodates_valid_utf8_fields()
    ensures
        4 * (100 + 254 + 5000) < MAX_REQUEST_BODY_BYTES,
{
}

/// 補題: 秘匿すべきリポジトリ内部エラー（`NotFound`, `Infrastructure`, `CorruptedData`）は
/// いずれも外部応答で完全に同一の `(500, InternalServerError)` に写像され、内部原因を漏洩しない（非干渉性）
pub proof fn lemma_sensitive_repository_errors_indistinguishable(
    k1: RepositoryFailureKind,
    k2: RepositoryFailureKind,
)
    requires
        is_sensitive_repository_failure_spec(k1),
        is_sensitive_repository_failure_spec(k2),
    ensures
        decide_public_error_spec(classify_repository_failure_spec(k1))
            == decide_public_error_spec(classify_repository_failure_spec(k2)),
        decide_public_error_spec(classify_repository_failure_spec(k1))
            == (500i64, PublicErrorMessage::InternalServerError),
{
}

}

#[cfg(kani)]
mod kani_proofs {
    use core::convert::TryFrom;

    use super::*;

    /// 証明: `bytes_eq` が任意のバイトスライス（最大 6 バイト）において標準の `==` と完全一致すること
    #[kani::proof]
    #[kani::unwind(8)]
    fn proof_bytes_eq_matches_core_slice_eq() {
        let lhs_buf: [u8; 6] = kani::any();
        let rhs_buf: [u8; 6] = kani::any();
        let lhs_len: usize = kani::any();
        let rhs_len: usize = kani::any();
        kani::assume(lhs_len <= lhs_buf.len());
        kani::assume(rhs_len <= rhs_buf.len());

        let lhs: &[u8] = &lhs_buf[..lhs_len];
        let rhs: &[u8] = &rhs_buf[..rhs_len];
        assert_eq!(bytes_eq(lhs, rhs), lhs == rhs);
    }

    /// 証明: SSoT定数と `HttpMethod` / `ApiPath` 列挙型の `as_bytes`・`parse_*`・`TryFrom` が
    /// 全バリアントで完全な双方向一致（ラウンドトリップ）を満たすこと
    #[kani::proof]
    #[kani::unwind(20)]
    fn proof_ssot_enums_roundtrip_and_try_from() {
        let methods: [HttpMethod; 3] = [HttpMethod::Options, HttpMethod::Post, HttpMethod::Get];
        let mut mi: usize = 0;
        while mi < methods.len() {
            let m: HttpMethod = methods[mi];
            let raw: &[u8] = m.as_bytes();
            assert_eq!(parse_http_method(raw), Some(m));
            assert_eq!(HttpMethod::try_from(raw), Ok(m));
            mi += 1;
        }

        let paths: [ApiPath; 2] = [ApiPath::Inquiry, ApiPath::Inquiries];
        let mut pi: usize = 0;
        while pi < paths.len() {
            let p: ApiPath = paths[pi];
            let raw: &[u8] = p.as_bytes();
            assert_eq!(parse_api_path(raw), Some(p));
            assert_eq!(ApiPath::try_from(raw), Ok(p));
            pi += 1;
        }
    }

    /// 証明: 既知メソッド・パス・近似パス・空文字を含む全組合せで
    /// `route_method_and_path` が仕様の文字列パターンマッチと完全一致すること
    #[kani::proof]
    #[kani::unwind(20)]
    fn proof_route_method_and_path_matches_specification() {
        let method_idx: u8 = kani::any();
        kani::assume(method_idx < 6);
        let method: &str = match method_idx {
            0 => "OPTIONS",
            1 => "POST",
            2 => "GET",
            3 => "PUT",
            4 => "DELETE",
            _ => "",
        };

        let path_idx: u8 = kani::any();
        kani::assume(path_idx < 6);
        let path: &str = match path_idx {
            0 => "/api/v1/inquiry",
            1 => "/api/v1/inquiries",
            2 => "/api/v1/inquiry/",
            3 => "/api/v1/inquirie",
            4 => "/",
            _ => "",
        };

        let actual: Route = route_method_and_path(method, path);
        let expected: Route = match (method, path) {
            ("OPTIONS", "/api/v1/inquiry") | ("OPTIONS", "/api/v1/inquiries") => Route::Options,
            ("POST", "/api/v1/inquiry") => Route::CreateInquiry,
            ("GET", "/api/v1/inquiries") => Route::FindInquiries,
            (_, "/api/v1/inquiry") | (_, "/api/v1/inquiries") => Route::MethodNotAllowed,
            _ => Route::NotFound,
        };

        assert_eq!(actual, expected);
    }

    /// 証明: 既知パスへの `OPTIONS` は常に `Route::Options`（204 No Content）となり、
    /// 未定義長のパスへの `OPTIONS` は `Route::NotFound`（404）となること
    #[kani::proof]
    #[kani::unwind(20)]
    fn proof_options_routing_and_body_precheck() {
        assert_eq!(route_bytes(OPTIONS, INQUIRY_PATH), Route::Options);
        assert_eq!(route_bytes(OPTIONS, INQUIRIES_PATH), Route::Options);
        assert_eq!(static_route_status_code(Route::Options), Some(204));

        let path_buf: [u8; 14] = kani::any();
        let path_len: usize = kani::any();
        kani::assume(path_len <= path_buf.len());
        // 14バイト以下は 15バイトの `/api/v1/inquiry` にも 17バイトの `/api/v1/inquiries` にも一致しない
        assert_eq!(route_bytes(OPTIONS, &path_buf[..path_len]), Route::NotFound);

        let body_len: usize = kani::any();
        let is_b64: bool = kani::any();
        assert_eq!(
            is_request_body_acceptable(body_len, is_b64),
            !is_b64 && body_len <= MAX_REQUEST_BODY_BYTES
        );
    }

    /// 証明: インフラ・データ破損・未検出エラーはすべて同一の `500 internal server error` に
    /// サニタイズされ、内部詳細文字列が外部へ漏洩しないこと
    #[kani::proof]
    fn proof_error_sanitization_and_status_codes() {
        let domain_res: (i64, PublicErrorMessage) =
            decide_public_error(UsecaseErrorCategory::DomainValidation);
        assert_eq!(domain_res.0, 400);
        assert_eq!(domain_res.1.as_str(), "invalid request");

        let dup_res: (i64, PublicErrorMessage) = decide_public_error(classify_repository_failure(
            RepositoryFailureKind::Duplicate,
        ));
        assert_eq!(dup_res.0, 409);
        assert_eq!(dup_res.1.as_str(), "inquiry already exists");

        let not_found_res: (i64, PublicErrorMessage) =
            decide_public_error(classify_repository_failure(RepositoryFailureKind::NotFound));
        let infra_res: (i64, PublicErrorMessage) = decide_public_error(
            classify_repository_failure(RepositoryFailureKind::Infrastructure),
        );
        let corrupted_res: (i64, PublicErrorMessage) = decide_public_error(
            classify_repository_failure(RepositoryFailureKind::CorruptedData),
        );

        assert_eq!(not_found_res, infra_res);
        assert_eq!(infra_res, corrupted_res);
        assert_eq!(infra_res.0, 500);
        assert_eq!(infra_res.1.as_str(), "internal server error");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssot定数とhttp_methodおよびapi_path列挙型が相互変換できる() {
        assert_eq!(HttpMethod::Options.as_bytes(), OPTIONS);
        assert_eq!(HttpMethod::Post.as_bytes(), POST);
        assert_eq!(HttpMethod::Get.as_bytes(), GET);
        assert_eq!(HttpMethod::try_from("OPTIONS"), Ok(HttpMethod::Options));
        assert_eq!(HttpMethod::try_from("POST"), Ok(HttpMethod::Post));
        assert_eq!(HttpMethod::try_from("GET"), Ok(HttpMethod::Get));
        assert_eq!(HttpMethod::try_from("DELETE"), Err(UnknownHttpMethod));

        assert_eq!(ApiPath::Inquiry.as_bytes(), INQUIRY_PATH);
        assert_eq!(ApiPath::Inquiries.as_bytes(), INQUIRIES_PATH);
        assert_eq!(ApiPath::try_from("/api/v1/inquiry"), Ok(ApiPath::Inquiry));
        assert_eq!(
            ApiPath::try_from("/api/v1/inquiries"),
            Ok(ApiPath::Inquiries)
        );
        assert_eq!(ApiPath::try_from("/unknown"), Err(UnknownApiPath));
    }

    #[test]
    fn optionsメソッドは既知パスで204かつ未知パスで404になる() {
        let r1: Route = route_method_and_path("OPTIONS", "/api/v1/inquiry");
        let r2: Route = route_method_and_path("OPTIONS", "/api/v1/inquiries");
        let r3: Route = route_method_and_path("OPTIONS", "/unknown/path");
        assert_eq!(r1, Route::Options);
        assert_eq!(r2, Route::Options);
        assert_eq!(r3, Route::NotFound);
        assert_eq!(static_route_status_code(r1), Some(204));
        assert_eq!(static_route_status_code(r3), Some(404));
    }

    #[test]
    fn 内部リポジトリエラー3種はすべて同一の500レスポンスに秘匿される() {
        let nf: (i64, PublicErrorMessage) =
            decide_public_error(classify_repository_failure(RepositoryFailureKind::NotFound));
        let infra: (i64, PublicErrorMessage) = decide_public_error(classify_repository_failure(
            RepositoryFailureKind::Infrastructure,
        ));
        let corrupted: (i64, PublicErrorMessage) = decide_public_error(
            classify_repository_failure(RepositoryFailureKind::CorruptedData),
        );

        assert_eq!(nf, (500, PublicErrorMessage::InternalServerError));
        assert_eq!(nf, infra);
        assert_eq!(infra, corrupted);
    }

    #[test]
    fn ドメインエラーは400かつ重複エラーは409に変換される() {
        let domain_err: (i64, PublicErrorMessage) =
            decide_public_error(UsecaseErrorCategory::DomainValidation);
        let dup_err: (i64, PublicErrorMessage) = decide_public_error(classify_repository_failure(
            RepositoryFailureKind::Duplicate,
        ));

        assert_eq!(domain_err, (400, PublicErrorMessage::InvalidRequest));
        assert_eq!(dup_err, (409, PublicErrorMessage::InquiryAlreadyExists));
    }
}
