//! Loyalty & Gift Card domain: digital stamp cards and atomic prepaid gift card ledger.

pub mod error;
pub mod gift_card;
pub mod models;
pub mod service;

pub use error::LoyaltyError;
pub use gift_card::{
    issue_gift_card, issue_gift_card_in_tx, redeem_gift_card_atomic, redeem_gift_card_in_tx,
    refund_gift_card, refund_gift_card_in_tx,
};
pub use models::{
    GiftCardDto, IssueGiftCardRequest, RedeemGiftCardRequest, RefundGiftCardRequest,
    StampResultDto,
};
pub use service::{adjust_customer_stamps, adjust_customer_stamps_in_tx};
