//! カーネル共通のエラー型。
//!
//! 本家 MikanOS の `Error` クラス (`error.hpp`) に相当する。
//! 本家は 25 個の列挙子を最初から持つが、ここでは実際に使うものだけを定義し、
//! 必要になった時に足す。
use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelError {
    /// 空きフレームが無い
    NoEnoughMemory,
    /// ELF など、ファイルの構造が想定と違う
    InvalidFormat,
    /// 指定された ID のタスクが存在しない
    NoSuchTask,
    /// ELF以外の実行不可ファイル
    InvalidFile,
    /// ファイル作成先がディレクトリである
    IsDirectory,
    /// 指定されたエントリが存在しない
    NoSuchEntry,
    // すでに割り当て済み / ページレベル権限違反
    AlreadyAllocated,
    // アドレスがデマンドページング範囲外
    IndexOutOfRange,
}

/// カーネル内の処理結果。エラー側は常に [`KernelError`]。
pub type Result<T> = core::result::Result<T, KernelError>;

impl fmt::Display for KernelError {
    /// 本家の `Error::Name()` 相当。画面表示用に列挙子名をそのまま出す。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}
