use super::*;

#[tokio::test]
async fn agy_expired_approval_is_unanswered_and_never_grants_authority() {
    use claude_turn::ToolAnswer;
    let timeout = tokio::time::timeout(Duration::ZERO, std::future::pending()).await;
    assert_eq!(approval_answer(timeout), ToolAnswer::Unanswered);
    let expired = failure(409, "approval_expired");
    assert_eq!(approval_answer(Ok(Err(expired))), ToolAnswer::Unanswered);
    let changed = failure(409, "approval_request_changed");
    assert_eq!(approval_answer(Ok(Err(changed))), ToolAnswer::Deny);
    assert_eq!(approval_answer(Ok(Ok(false))), ToolAnswer::Deny);
    assert_eq!(approval_answer(Ok(Ok(true))), ToolAnswer::Allow);
}
