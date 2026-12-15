//! Shared-pool call custody capture for Google Antigravity (`agy acp --stdio`).
use super::*;
use hagency_runtime::{
    acp::schema::{ContentBlock, StopReason},
    owned::{AntigravityUsageEvidence, OwnedAntigravitySession},
};

impl SharedCallCustody {
    fn check_antigravity_capture(&self, process: &OwnedAntigravitySession) -> Result<(), Error> {
        if self.sink.original().runtime()? != "antigravity"
            || self.call.scope.registry.closed.load(Ordering::Acquire)
            || !self.sink.source().has_live_activity()
            || !self.sink.source().same(
                &process
                    .shared_process_source()
                    .map_err(|_| Error::LocalAuthority)?,
            )
        {
            return Err(Error::LocalAuthority);
        }
        Ok(())
    }

    pub async fn start_antigravity_turn(
        &self,
        process: &mut OwnedAntigravitySession,
    ) -> Result<(), Error> {
        self.check()?;
        self.check_antigravity_capture(process)?;
        let input = self.model_input().to_owned();
        process
            .record_shared_prompt_input(&input)
            .map_err(|_| Error::OutcomeUnknown)?;
        process
            .start_prompt(vec![ContentBlock::text(input)])
            .await
            .map_err(|_| Error::OutcomeUnknown)?;
        let expected = self
            .context_input_digest()
            .unwrap_or_else(|| self.work.body_digest.clone());
        if !process.shared_call_matches(self.sink.source(), &expected) {
            return Err(Error::OutcomeUnknown);
        }
        Ok(())
    }

    fn antigravity_source(&self, process: &OwnedAntigravitySession) -> Result<Source, Error> {
        self.check_antigravity_capture(process)?;
        let source = process
            .observation_source()
            .map_err(|_| Error::LocalAuthority)?;
        let expected = self
            .context_input_digest()
            .unwrap_or_else(|| self.work.body_digest.clone());
        if source.is_retired()
            || !process.matches_observation_source(&source)
            || !process.shared_call_matches(self.sink.source(), &expected)
        {
            return Err(Error::LocalAuthority);
        }
        Ok(Source::Antigravity(source))
    }

    pub async fn bind_started_antigravity_turn(
        self,
        process: &OwnedAntigravitySession,
    ) -> Result<SharedCallSink, Error> {
        match self.antigravity_source(process) {
            Ok(source) => Ok(self.capture(source)),
            Err(error) => {
                self.finish_failed_start().await?;
                Err(error)
            }
        }
    }
}

impl SharedCallSink {
    pub async fn finish_antigravity(
        &mut self,
        process: &OwnedAntigravitySession,
        stop_reason: StopReason,
        evidence: Option<AntigravityUsageEvidence>,
        text: &str,
    ) -> Result<SharedWorkReceipt, Error> {
        let expected = self
            .custody
            .context_input_digest()
            .unwrap_or_else(|| self.custody.work.body_digest.clone());
        if !matches!(&self.source, Source::Antigravity(source) if process.matches_observation_source(source))
            || !process.shared_call_matches(self.custody.sink.source(), &expected)
            || self.terminal.is_some()
        {
            return Err(Error::LocalAuthority);
        }
        if let Some(ev) = evidence {
            self.usage = Some(Usage::Antigravity(ev));
        } else {
            self.usage_unaccounted = true;
        }
        self.sequence = self.sequence.saturating_add(1);
        self.terminal = Some(terminal_result(stop_reason, text));
        self.append_text(text);
        self.persist(false).await
    }
}

fn terminal_result(stop: StopReason, text: &str) -> TurnResult {
    match stop {
        // A provider can end on a tool call or its token limit. Its final
        // usage is still evidence even when there is no deliverable reply.
        StopReason::EndTurn | StopReason::MaxTokens | StopReason::MaxTurnRequests
            if text.is_empty() =>
        {
            TurnResult::Unknown
        }
        StopReason::EndTurn | StopReason::MaxTokens | StopReason::MaxTurnRequests => {
            TurnResult::Completed
        }
        StopReason::Cancelled => TurnResult::Interrupted,
        StopReason::Refusal => TurnResult::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_usage_can_be_recorded_without_fabricating_an_answer() {
        for stop in [
            StopReason::EndTurn,
            StopReason::MaxTokens,
            StopReason::MaxTurnRequests,
        ] {
            assert!(matches!(terminal_result(stop, ""), TurnResult::Unknown));
            assert!(matches!(
                terminal_result(stop, "done"),
                TurnResult::Completed
            ));
        }
        assert!(matches!(
            terminal_result(StopReason::Cancelled, ""),
            TurnResult::Interrupted
        ));
        assert!(matches!(
            terminal_result(StopReason::Refusal, ""),
            TurnResult::Failed
        ));
    }
}
