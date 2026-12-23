//! Loyalty & Prepaid Gift Card domain: deferred liability issuance, atomic redemption,
//! original-path gift card refunds, and customer stamp accrual/clawback.

pub mod error;
pub mod models;
pub mod service;

pub use error::LoyaltyError;
pub use models::{
    CustomerStampStatus, GiftCardLedgerResult, IssueGiftCardRequest, RedeemGiftCardRequest,
    RefundGiftCardRequest, StampAdjustmentRequest,
};
pub use service::{
    adjust_customer_stamps, issue_gift_card, redeem_gift_card_atomic, refund_to_gift_card,
};
