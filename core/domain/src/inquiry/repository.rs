//! # 問い合わせリポジトリトレイト
//!
//! 問い合わせの永続化処理を定義するトレイト。
//! infrastructure層でSeaORMを使用して実装する。

use alloc::boxed::Box;

use async_trait::async_trait;

use super::{entity::Inquiry, repository_error::InquiryRepositoryError, value_object::InquiryId};

/// 問い合わせリポジトリトレイト
///
/// ## フロー
///
/// ```text
/// `application`  
///     └─▶ `InquiryRepository::save`
///         └─▶ `infrastructure`
/// ```
#[async_trait]
pub trait InquiryRepository: Send + Sync {
    /// 問い合わせを保存する
    ///
    /// ## 引数
    ///
    /// - `inquiry`: 保存する問い合わせエンティティ
    ///
    /// ## 戻り値
    ///
    /// - `Ok(InquiryId)`: 保存された問い合わせのID
    /// - `Err(InquiryRepositoryError)`: リポジトリエラー
    async fn save(&self, inquiry: Inquiry) -> Result<InquiryId, InquiryRepositoryError>;
}
