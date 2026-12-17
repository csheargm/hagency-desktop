# ADR 0016: Time limits of Agent execution, the daemon's side

- Date: 2026-11-26
- Status: Accepted. The table at the end says what is implemented.
- Scope: Hagency Desktop and its embedded Hagency Client. The rules themselves
  are kept in one place, in `hagency-server`:
  [Time limits of Agent execution](https://github.com/hagency-org/hagency-server/blob/main/docs/design/hagency-time-limits.md).
  This record says what they mean for the owner daemon and for the room.

## Context

The server hands an owner's computer authority that ends by itself: a session,
leases for its Agents, commands to start a process, tickets, activity leases.
Each end had a number of its own, and three failures in production came from
the way they met. The last one is the one people saw: a message sent to two
Agents was answered by one, and under it stood "This message was not
processed; it will not retry automatically", with no word on which Agent and
nothing to press.

## Decision

The daemon follows the rules of the server's document. For the daemon they
come to this:

1. **A lease ends when the server's lease ends.** What the daemon holds
   follows the session's authorization window, up to two minutes: the
   session, an Agent's execution lease, and the activity lease of a working
   process, which never ends past the session's end. The activity lease
   follows the window since Desktop #243, which asks for it, and server
   #97, which issues it to a session that asks; a server from before #97
   issues 30 seconds, whatever the window.
   What it is offered (a start, a ticket, a command from a poll) has 30
   seconds and is offered again when missed. The daemon's local session bounds
   one request, never the run it belongs to.
2. **Renew early.** An Agent's execution lease is renewed every 5 seconds, or
   after half of what is left when that is sooner. The access token is
   refreshed as soon as a proof has lost 10 seconds of the window (at most
   once a minute for that reason) and always when a proof has 20 seconds or
   less left, so the lead stays near the window.

   The activity lease of a working process is renewed ten seconds after
   its grant, no later than twenty seconds before its end and no sooner
   than five seconds after its grant; a lease of twenty seconds or less is
   renewed half-way through. Its end is the earlier of the end counted from
   the request and the end on this computer's wall clock. All five drivers
   of a process take that moment from one function, `io::renewal_moment`
   (Desktop #243 and #251).
3. **A check that cannot be made is not a refusal.** Every failed step is
   decided, not asked, or without an answer, and that is worked out in one
   place. Only a decided failure ends work. The other two wait and ask again,
   and a wait keeps no local session between attempts.

   The Matrix sign-in is a protocol of its own, and the daemon's custody of
   it sorts its failures where they happen. A decided one ends the session:
   the homeserver refusing the token as unknown or missing; a session that
   holds no refresh token, or whose client the sign-in server has not
   registered or not signed in; the sign-in server refusing the refresh
   (an invalid grant, an invalid client, or a client it does not allow); a
   sign-in of another account or device; or a sign-in server that is not
   this server's. A timeout, or any other failure, is without an answer and
   waits.

   A refusal ends no more than its own message. The daemon saves each start
   of an Agent's process before it asks for it, and a saved start holds the
   place after the process it follows for the rest of the allowance period.
   The server may still make that start, so it is the one start the daemon
   asks for after that process; the server makes no second one either. When
   the server refused a start, the first one of a message or one that runs
   it again, and the message then ended (it waited out its time, it was
   stopped, or it was ended because the Agent had moved on), the start gives
   that place back as soon as the daemon reads the end, and the Agent's next
   message starts. It gives it back only when the message's status names no
   start the server made from it and this computer holds no command issued
   for it; the server starts nothing for a message that ended. Until the
   message ends, a refused start keeps its place and is sent again
   unchanged, unless the server refused it for the Agent's applied budget
   (below). An Agent with an applied budget gives the place back the same
   way, and a start that gave its place back before the budget was applied
   holds none after that. The daemon reads a message's status in
   both protocols, the budget one and the one before it, and each names only
   the starts of its own protocol. It keeps the end each one shows, so a
   start of either kind gives its place back whichever end it read first.
   A message that the Agent's budget queue ended, or whose reservation was
   fenced, has no block in the protocol before the budget and reads there
   as its intake, `blocked`, which never changes again. The daemon keeps
   that as the message's end, as it keeps `expired` and `cancelled`, so the
   message frees its place in the queue.
   The starts of an Agent with an applied budget have no allowance period:
   one that does not give its place back holds it for as long as the
   Agent's reservation lasts.

   A message that ends `cancelled` ends only itself, in both protocols. The
   server writes that end when the owner stops the Agent, and also when the
   message's room no longer holds the Agent (`room_authority_changed`),
   which leaves the Agent's run as it was; the status does not say which.
   So the daemon keeps it as the message's end and stops nothing else: the
   Agent's turns in its other rooms go on, and its next message of the same
   run starts. Before, the daemon read every `cancelled` as a Stop. It
   stopped the Agent's run on this computer, which ended its turns in every
   room and refused its later messages until the owner pressed Stop and Run
   again. A Stop made on this computer still stops the Agent's turns here at
   once. One made elsewhere reaches them through the server: the Stop ends
   the activity of each of the Agent's processes and fences them, so the
   next renewal of a turn's activity lease is refused
   (`shared_activity_expired_or_changed`) and the turn stops, as at any
   refused renewal. That renewal comes at most ten seconds after the last
   one, and while a turn's start is being asked for it may wait for those
   asks, eight seconds at most. A renewal that gets no answer keeps the
   lease to its end, as when the network is lost. The server starts nothing
   more in the stopped run, and the Stop ends the Agent's waiting messages.

   The daemon decides no new start in the protocol before the budget, first
   or retry, for an Agent this computer has applied a budget to, also when
   that protocol offers the message, and it starts no such Agent in that
   protocol for no message either. A message that comes before the budget
   is reported waits for the report, which this computer sends right after
   applying the budget. A start decided before the budget was applied is
   still sent. Once the budget is reported, the server refuses it
   (`shared_budget_execution_required`), and refuses it again every time,
   since an applied budget stays applied. It looks for a start of the
   message that it made before it reads the budget, so the refusal also
   says that it made none. The daemon keeps that refusal, with the start
   and the digest of the request it answered, and the start gives its place
   back at once and is never sent again. A message whose first start was
   refused is then taken up by the budget protocol, as if no start had been
   decided for it. A message that the server blocked for its used-up
   allowance before the start reached it reads `budget_blocked` with no
   start named; once a budget is applied here, the daemon sends its saved
   start again, unchanged, so that this refusal gives the place back too.
   A message whose retry was refused has a start the server made, so the
   budget protocol ends it, and the retry holds no place a later message
   needs. No other refusal gives a place back before its message ends: the
   server's other refusals of a start can change from one try to the next,
   or name a start it made.

   The start of a turn, the request that has the server record that a
   message's work began, is asked again within its process when it gets no
   answer (Desktop #270). Before #270 it was asked once, and a start without
   an answer left the message unknown, so its sender had to send again a
   message that never ran. It is asked under the attempt that the store gives
   out once per message, after it has saved that the start was asked for.
   When an ask gets no answer, the same attempt asks again, at most three
   more times and two seconds apart, each time under a fresh proof of the
   lease in force then, and never once the lease has ended on either clock or
   20 seconds after the first ask.

   No driver renews the lease while the start is asked and its call is
   issued. A renewal moves the lease's epoch, on the server and on this
   computer, and the start is taken and its call issued under one epoch:
   the server refuses an ask made under the epoch a renewal replaced
   (`shared_activity_expired_or_changed`, a decided refusal), and the store
   does not issue the call for a start answered under it. A renewal beside
   the start therefore ended a message that never ran without its turn, or
   left it unknown when the server had recorded the start. The Codex
   driver renews only between its steps. The Claude and Octos drivers,
   which renew beside their other steps, hold the renewal across the start
   and its issue. While the renewal is held, the start is not asked again
   past the latest moment of that renewal: twenty seconds before the
   lease's counted end, or, for a lease too short for that, its renewal
   moment. Asked to the counted end, a late answer would come with the
   renewal long due and seconds of the lease left, and a start the server
   had just recorded would fail if that renewal did not finish in time. So
   the asks hold the renewal up by one ask at most, as the single ask did:
   an ask begun just before that moment finishes first, within its
   15-second request timeout, as any request under way does. Under a lease
   of 30 seconds or less, that latest moment is the renewal moment, ten
   seconds or less after the grant, so every driver makes the renewal
   before the start when it is due or falls due within 8 seconds: the time
   the asks take when each comes back at once, the first and three more two
   seconds apart, and one gap more for the asks themselves. A start begun a
   second before the renewal moment was otherwise asked once. The renewed
   lease leaves the asks 5 to 10 seconds, not the 20 they have under a
   longer window; that is a known bound. The line that ends the asks of a
   start without an answer says what ended them: their number, the
   renewal, or their 20 seconds. Work that ends before the start is asked
   is named with the step it ended at: the renewal before the start, or
   the step that takes the start's proof and records its attempt. The
   Claude and Octos drivers make the renewal and the start through one
   function, and the three Codex drivers make the renewal, the proof and
   the record of the attempt through another; both are tested with a
   stand-in lease. A test that needs the offline runtime probe runs the
   Codex steps in a driver, and the native regression gate runs it
   (`native-unanswered-exchange`).

   The server answers a start it recorded before with `newlyStarted: false`,
   and no other: both start routes, the plain one and the one with the
   thread's context, refuse work that ended before it began with 409
   `shared_work_not_started` (server #120). The daemon reads that refusal as
   it reads every refusal with a status below 500 that it does not name
   otherwise, as decided (`NativeError::said`): the start is not asked again,
   and the run ends as for any refusal, which is not read as "not started"
   either (below). The daemon takes `newlyStarted: false` only after an ask
   of the same attempt got no answer, issues the call for it once, and saves
   that it came after such an ask. To a first ask it is a replay, and the
   message stays unknown. This cannot run a turn twice: only the process that
   holds the attempt can ask with it, the server takes a start only under
   that process's activity lease, a restart is a new process that is given no
   attempt for the same message, and the turn is sent only by the call issued
   for an answer the store took. It rests on one rule of the server: while
   the lease is live and an ask is unanswered, nothing moves the work past
   started. An owner's stop, the sweep of ended leases, a new period and a
   retired budget each end the activity or fence the work, and the server
   refuses the next ask for that before it says whether the start is new.
   Such a refusal ends the run as any refusal does, and does not say that the
   work never began, so the message stays unknown to this computer. No code
   here reads a refusal as "not started": that the work never began is the
   server's own record, which it answers with
   `shared_work_definitively_not_started`. When the asks run out or the lease
   ends, the message is unknown.

   An owned Agent's own steps and the session's renewal are read by the same
   rule (Desktop #246). A refusal this computer makes itself is decided and
   says why. A clock behind the server's makes none. A reply's authorization
   that came without the server's date, and that such a clock read as longer
   than any the server issues, was refused as `execution_clock_behind`, which
   ended the run, and the Agent's panel said that this computer's clock is
   wrong and what to change (#255). That authorization was held to the
   session's proof all the same, so the refusal kept nothing safe. It is now
   held as a lease without the date is, and refused for nothing (Desktop #279;
   Known bounds). No step makes that code any more; the panel still explains
   it when an older build reports it. An answer that does not carry the
   server's code is not a decision, so a 401 or 403 without one signs no one
   out; the proof in hand is kept and the renewal asked again.

   The start of an owned Agent's turn follows the rule of a pooled turn's
   start (Desktop #246): asked again with the same execution id while an ask
   decides nothing, at most three more times, 2 seconds apart, within 20
   seconds of the first ask and not once the runtime has stopped at the end
   of its lease, each time with the device's proof as it is then. Before #246
   it was asked once, and any failure that was not a decision ended the turn
   as unknown, even one that never left this computer (no proof of the device
   to send it with, no connection). A failure before anything was sent
   (`execution_not_sent`) is asked again and marks nothing. An ask that was
   sent and got no answer marks the attempt, and the mark stays. Only after
   such an ask is the server's answer that the start is not new
   (`newlyStarted: false`) taken as that ask's record, and the turn runs; on
   a first ask that answer keeps the turn from running. After a marked ask, a
   refusal leaves the turn unknown: the device path has no answer that says a
   start was never made, and the checks that refuse a repeat (an owner's
   stop, the lease, the room) come before the server reads the execution id.
   The mark is kept in memory only. A restart turns every attempt it finds
   prepared or running unknown before it asks anything, and the ledger makes
   an execution id only for a message just acknowledged, so no later process
   asks with that id or takes such an answer for it.

   A renewal that the server refuses for a reason of the request, not of
   the session, keeps the proof in hand to its end too: the server still
   trusts that proof. The server makes such a refusal only for a request it
   cannot read, one that reaches no route of it, or a fault of its own
   configuration, and it answers the same every time it is asked. So once
   the proof in hand has ended, the same refusal ends the session as a
   refusal of the session does (Desktop #246): a session shared with the
   Matrix sign-in is resumed with a fresh proof, and any other one asks for
   a sign-in.

   A renewal of the session whose answer shows this computer's clock ahead
   of the server's by the whole window, which no wait puts right, is
   decided too, as `execution_clock_ahead`: by the server's date (Desktop
   #246), or, behind a proxy that drops the date (#279), when an answer
   that says it was not stored (`Cache-Control: no-store`, no age but 0)
   carries a proof that this computer's clock reads as over by more than
   the request took and 2 seconds more. The server gives no proof that is
   over when it handles the request, so only a clock ahead reads one so
   (Known bounds). Every step that needs the session's proof reports it
   so, with status 409. The session is kept and not asked again for 30
   seconds unless the clock is set meanwhile, an Agent's run ends with
   that code, and its panel says that the clock is ahead and what to
   change. The log says whether the answer had the server's time
   (`dated`). A sign-in on the owner's Matrix token, its restore,
   and a sign-in in the console name it the same way (#284); before, they
   read it as `authorization_time_window_unavailable`, or the restore as
   `native_resume_unavailable`. The daemon asks such a sign-in again, as
   one that got no answer, with a wait that grows to a minute, and the
   saved credential is kept. Meanwhile the owner dashboard shows hosting as
   offline and says that this computer's clock is ahead, that automatic
   date and time should be turned on, and that hosting then resumes by
   itself.

   The daemon reads a failed opening of the owner, its sign-in included,
   first by the one table: one that was not asked or got no answer is asked
   again. One whose scope was replaced is not, as the opening has just taken
   a fresh scope. The opening's own table then adds failures that the one
   table reads as decided, since the step asked again at once gets the same
   answer, but that pass with time and no act of the owner's: a code named
   unavailable (a root another process still holds, for one), a source root
   that changed during the opening, a drain still running, and a clock
   ahead. Only the whole opening is asked again for them, after its cleanup,
   never the step. A refusal of the owner's sign-in is in neither. Before
   (Desktop #291), the daemon read an opening by its own table alone, and a
   busy local store (`management_capacity`) or a store write whose outcome
   was not known failed hosting until it was started again.

   An answer that came across a sleep of this computer is no answer
   (#284). The monotonic clock that counts a request stands still while
   the computer sleeps, so a proof the server gave before the sleep reads
   as over after it, by the server's date as well, and was decided as a
   clock ahead: the session paused for 30 seconds, and each run ended as
   `execution_clock_ahead`. The wall clock is read when the request goes
   out; when it ran on by more than 2 seconds beyond the monotonic clock
   until the answer, the answer is read as none and asked again. A wall
   clock set forward during a request reads the same way.

   A refusal caused by this process's own renewal counts as not asked
   (Desktop #251). The Claude and Octos drivers renew an Agent's
   activity lease beside the steps before its turn: the poll, the binding,
   the acknowledgement and the context. Each renewal moves the lease's
   epoch, and the server takes these steps only under the epoch in force
   (`shared_activity_expired_or_changed`). So a step is refused when a
   renewal is applied while it is under way. It is also refused when it
   goes out under the epoch of a renewal that the server applied but whose
   answer this computer had not yet taken. Such a step is asked again after
   its gap, under a fresh proof, when that proof carries a later epoch.
   A renewal whose answer has not come by then, lost or held toward its
   timeout, may already have moved the epoch on the server. The fresh
   proof then waits for that answer, looked for a gap at a time, at most
   until the lease the step was asked under ends (Desktop #276). A lost
   answer does not end the wait: the same renewal is sent again, and the
   server answers it with the epoch it moved to the first time. When the
   epoch has not moved and no renewal of this process is waiting for its
   answer, an owner's stop or the sweep of ended leases refused the step,
   and the refusal is decided. It is handed on as decided too when that
   lease ends before the renewal's answer comes, since the lease's end
   ends the run anyway. The server answers these steps a second time with
   what it answered the first time, so asking again is safe. The start of
   a turn is not asked again this way: no renewal runs beside it (#270).
4. **The end of a lease is the server's.** The daemon holds it two ways:
   counted from the moment it sent the request, with the time the server put
   in its answer, and read against its wall clock, which keeps running while
   the computer sleeps (the counted time does not). The earlier of the two
   ends the lease. The wall clock may only end a lease early: it extends none
   and refuses none.

   The same holds for each command the server offers for a managed Agent:
   the start of its process (the first one, and each one after it, before
   and under an applied budget), the check of its Matrix account, the start
   of its runtime in the protocol before shared execution, its reservation,
   a project's reservation of capacity, a raise of its budget and the
   renewal of its period. The store checks a command when it is delivered
   and again in the transaction that takes it, against two ends: the end
   of its delivery, counted from the request that fetched it with the time
   in the server's answer, and the command's own end (`expiresAtMs`) on the
   wall clock. The earlier one ends it. The time the server issued it
   (`issuedAtMs`), written with the server's clock, is never read against
   this computer's, so a computer whose clock is behind takes a fresh
   command for the whole of its delivery, and a clock ahead only ends one
   early. The checks are in the store's `managed_agents/custody/`
   (`shared_execution/claim.rs`, `shared_execution/attempt.rs`,
   `shared_execution/budget_attempt.rs`, `matrix_check.rs`, `runtime.rs`
   and `budget/writer.rs`), in `managed_agents/reserve.rs` and
   `managed_agents/periods.rs`, and in `capacity.rs`.

   A reservation is not refused for the start of its grant's period either.
   The server offers an Agent's reservation, and a project's reservation of
   capacity, only inside its grant's period on its own clock. A grant this
   computer made for its current period started before any command under
   it, so the store does not check that start. A pool's renewal is made
   ahead of its period, and the store counts capacity under it only from
   its start on this clock, so a reservation under a renewal that arrives
   before then waits: the store answers that it is busy, saves nothing, and
   takes the command when the server offers it again after its delivery has
   lapsed. The commands of the coordinator protocol that the store checks
   itself, an Agent's stop, start, retirement, cleanup or rename and a
   project's setup, do not read their issue time against this computer's
   clock either.

   An Agent's execution lease and the authorization of each reply of an owned
   Agent are counted from their request with the answer's date (Desktop
   #246), and the session's proof is held against both ends, so a proof slept
   through is not used for its last awake seconds. An owned Agent's run whose
   execution lease the wall clock ended while its counted end still lay
   ahead, as after a sleep through it or a clock set forward, ends as
   `execution_lease_elapsed`, not as a failure to reach the server. So does
   one whose renewal the server or this computer refused once that lease
   was over, as when the renewal went out before the lid closed and its
   answer came after the wake: the proof it went out under has ended too,
   and the check of that proof refuses it (Desktop #291). Before, it ended
   as `authorization_or_lease_lost`. The service starts it again. Whether
   the token needs refreshing is decided on the end the server counted, not
   on what the wall clock left of it. Counting takes the time in the
   answer's `Date` header, which the server process or a proxy in front of
   it writes, or the time in its body (below), against the end the server
   wrote
   from its database clock: it assumes the two clocks agree to within a
   second.

   On the wall clock, the session's proof, an owned Agent's execution lease and
   the authorization of each of its replies (Desktop #294), and the activity
   lease of a pooled turn, which the store's commit gate reads too (Desktop
   #299), are held to their end in this computer's terms
   (`hagency_core::wall_end`): where what the count of the answer left from the
   request runs out, read from the wall clock as it stood when the request went
   out, when that lies more than a second before the end the server stated, and
   the stated end otherwise. A clock behind the server's reads the stated end
   late by as much as it is behind, and a clock ahead reads it early already, so
   only a clock behind moves the end. Before, after a sleep that went past the
   end by less than this computer's clock was behind, the proof, the lease or
   the authorization was held that much past the server's end: no step the
   server checks succeeded in that time, but an owned Agent ran on while another
   device of the owner could take its lease over, a reply could still be sent to
   the room, and a pooled turn ran on while the store took its records. The
   second is not to be tightened or widened.
   On a clock that is right the end in this computer's terms lies a second
   plus the request's transit before the stated one: the count runs from
   the request's send, while the server read its clock when the request
   reached it, and it charges a whole second for the server's time, which a
   `Date` gives to its second. What the `Date` rounds away comes off that
   second, so with a `Date` the server's own figure is kept when the
   request took less than that, and the end in this computer's terms is
   used otherwise. The time in the body is read to the millisecond and
   charged the same second, so an answer timed in its body always gets the
   end in this computer's terms: that is the end the monotonic count gives
   the proof, and nothing ends sooner for it while the computer is awake. A
   clock behind by less than the second keeps an end at most a second late,
   the same second the wall clock is read with everywhere here
   (`WALL_CLOCK_SLACK`, `LEASE_COUNT_SLACK`); wider, it would keep an end
   later than that. For the activity lease the wall clock at the request's
   send is reconstructed rather than recorded (Known bounds).

   An answer to a renewal of the session that comes without the date, behind
   a proxy that drops it, cannot show a window longer than the default one,
   nor tell it from a clock that is behind. Its proof is not refused but held
   to 30 seconds from the moment its request went out (Desktop #246), and to
   what this computer's clock leaves of it, however long it reads (#279): the
   server counts the window it gave from when it handled the request, which
   is later, so the proof ends here before it ends there. Before, a proof
   that read 31 seconds or less was read with this computer's clock alone. A
   proof that the owner's Matrix token cut shorter than the window is held to
   where an earlier proof places the session's end (Known bounds). Every
   renewal asks for the longer window, under both headers, whatever the
   answers before it said of the server's clock (Desktop #291): how long a
   proof is held depends only on what its answer lets this computer read.
   The end the server states then moves on with its clock from one renewal
   to the next, which is what an undated proof is read against. Before, a
   renewal after an undated answer asked for 30 seconds only (#279), and a
   session asked for the longer window first only when the answers that
   made it carried the date (#284). The server kept the longer end it had
   given to an earlier ask, so after a sleep or a restart this computer
   could hold no proof for as long as its answers lacked the date (Known
   bounds). A proof held so that this computer holds none is logged at info
   level, with where the read before places the session's end; before, it
   was logged at debug level only. So is each change between proofs read
   with the server's time and proofs read without it, once, not at every
   renewal (Desktop #294): without it the window is in effect 30 seconds,
   whatever the server grants, and every lease is held to the proof. The
   line names the answer that lacked the time, the sign-in's grant, a
   renewal or the identity check after it, and why: it carried neither a
   date nor a time in its body (`no_time`), it did not say that it was not
   stored, so that its time was not taken (`maybe_stored`, as behind a proxy
   that drops `Cache-Control` or adds an `Age`), or its date could not be
   read (`unreadable_date`). A restored session, made by no answer, says
   nothing until a proof is read without the time. A sign-in asks for no
   longer window, and its server gives the default one, but without the
   date a computer whose clock is behind reads that one as longer too. A
   sign-in, and the restore of a session, read their proofs as a renewal
   does: an undated one is held to 30 seconds from its request, so behind
   such a proxy a computer whose clock is behind can sign in too.

   The server's time also comes in the body of its answers to a sign-in, to
   a renewal of the session and to an identity check (`observedAtMs`,
   Desktop #291, server #126), which a proxy that drops the date leaves. The
   server reads it on the clock it counts the session's end on, once it has
   stored that end, so no earlier than the time the end was counted from:
   read with it, a proof can only end early. This computer reads it in
   place of the date, and charges it the second the date rounds away too,
   although it is in milliseconds: one rule for both, which can only end a
   proof early, so such a proof is read as a dated one is, behind such a
   proxy as well. It is taken from the answer to a request that no store
   serves, and from an identity check, which a store could serve, only when
   that answer says it was not stored, as the date is. Each renewal ends
   with an identity check, and the proof is held to the earlier end of the
   two, so a renewal holds the longer window behind such a proxy only when
   the identity check carries the server's time as well. An answer from a
   server without it is read by its date, and without both as above.

For the room:

5. **A message that ended without a turn says for which Agent.** When a
   message went to several Agents, the notice has a line for each one that
   has something to say, with its name. An Agent that did not process the
   message is named even when it was the only one, when the status gives
   its Matrix ID. A row without one has a line without a name, and nothing
   is offered for its Agent, which no new message could mention. A message
   that arrived while its Agent was stopped tells its sender that the Agent
   is stopped and that the message can be sent again once it runs (rule 6),
   and anyone else that the Agent is paused; from a server that does not
   say why a message is not offered, its sender reads that too. Once the
   Agent runs again, its sender reads that the Agent did not process it.
   An encrypted message reads as a plain one: since server #122,
   the row it would be if it were for the Agent (`ifMentioned`) has the
   same state, reason, end and why it is not offered as a plain message's
   row (`paused` at receipt or until a manual start, `cancelled` by an
   explicit stop or before the run began, and `agent_stopped` while the
   Agent does not run). It does so for 7 days: the server keeps the row of
   an encrypted message for an Agent that has not taken it for 7 days. A
   message to an Agent stopped for longer is then listed no more: its card
   says nothing of that Agent, and it is not offered once the Agent runs
   again, where a plain message would be. One end can differ: a stop after
   the message's 24 hours or its allowance period were over turns the row
   it would be (`ifMentioned`) from `expired` (`event_expired`) into
   `cancelled` (`explicit_stop`), as the server reads the end of such a
   row in the order its admission would give it (its document on time
   limits says so). Every reader reads the same line either way, and its
   sender is offered the same.
6. **Its sender can send it again.** "Send again" sends the same message as a
   new one, in the same thread, that mentions only the Agents it is offered
   for when it is pressed: those that did not process it and that this
   window has not sent it again to. An Agent whose own end comes later is
   offered on its own then. An Agent that already answered is not asked
   twice. The first message stays as it ended.

   The server decides where it is offered, and says so for each Agent in the
   message's status. It offers it for a message that ended without a turn:
   one that waited out its time, one that was stopped while it waited or
   arrived while the Agent was stopped, one whose start failed for good (an
   Agent with an applied budget included, whose protocol tries no start
   again), one whose start its computer did not report on in time and that
   ended as never started, one that was waiting when its Agent's executor
   ledger was replaced (these two since server #119), one whose process ended
   before the turn began, and one given to a process that lives on and never
   begins it, which the server gives up once its message's 24 hours are over
   (`event_expired`, since server #120). It offers it only to the message's
   sender, and only while the Agent is in the room and has not been stopped.
   A message that waits for the Agent's allowance is not offered while it
   waits: its notice says so, and shows the Agent's manager, or its pool's
   administrator, the pool request that would let it go on; once the message
   has ended, the notice shows neither. When it has waited a day, or when the
   allowance period turns first, the message has ended without a turn. It is
   offered like the others once a copy sent then could run: not while the
   Agent's allowance is still used up, nor, in the same period, while the
   budget that held the message is still the one applied. Until then its
   notice says why (below). Nor is it offered for a run whose outcome is
   unknown, which may have acted or cost something and has its review
   instead, nor for a message that is still waiting. The review of the
   original task records is shown only to a reader whom the status allows to
   read them (`viewerCanReview`: the Agent's manager, or the administrator of
   its project or pool); anyone else, the owner of the computer that runs the
   Agent included, reads who can review them, and from a server that does not
   say, every reader has the review as before.

   When the status says why a message that ended without a turn is not
   offered to its sender (`notOfferedBecause`), the notice says so, and names
   the Agent when the status gives its Matrix ID. The status says it only
   when no Agent a copy is sent to could run it, when a copy sent now would
   wait for the same allowance, or when it could run but for its Agent. For
   an Agent that is stopped (`agent_stopped`), the line says that the Agent
   did not process the message, that it is stopped, and that the message can
   be sent again once the Agent runs again. For one that runs but cannot take
   a new message in the room now (`agent_unavailable`), it says that the
   Agent is not available now, and that the message can be sent again once
   the Agent can take messages in the room again. For one whose allowance a
   copy would wait for as the message did (`allowance_spent`, server #119),
   it says that the Agent's allowance is used up, and that the message can be
   sent again once the allowance period turns or a budget is applied; for an
   Agent whose allowance has no periods (`allowance_spent_no_period`, server
   #120), that it can be once a budget is applied to the Agent. For an Agent
   whose reservation has ended (`agent_retired`, server #120), it says that
   the Agent cannot take messages in the room now, and that the message can
   be sent again if the Agent is reserved again: the server offers it again
   then. For an Agent the status does not name (`agent_unnamed`), and from a
   server that does not say why, the line stays as rule 5 has it. A server
   before #119 gives a message that has ended no allowance state: one that
   ended while it waited for allowance reads as a message that was not
   processed, with no line about the allowance.

   A message that the computer blocked because it could not count the
   Agent's earlier usage cannot run in that period, whatever anyone does.
   When the server ends it at once (`endReason`), its notice says so, and
   says that a copy would end the same way until the Agent's next period
   has begun, which never comes for an Agent without periods. From then on
   it is offered as any other message that ended without a turn, and when
   the status says why it is not offered, its notice says so, as above.
   When the server lets it wait out its time, its notice says that it
   cannot start and that it ends within a day.

   It is offered on the message itself, on every message the room's status
   lists that can be sent again, and the notice at the end of the timeline
   offers it for the newest message too. Both read the same status, so an
   earlier message keeps its offer when a newer one arrives, and a click on
   either sends once. Where the notice would say why a message of the
   reader's own is not offered for an Agent, or that a copy would end the
   same way (above), the card on the message says so too, in the notice's
   words, with no button, so an older message keeps saying it when a newer
   one has the notice. So does it where the notice would say that the
   outcome of the message's run, or of its reply's delivery, is unknown:
   with the review of the original task records for a reader whom the
   status allows to read them, or the line that says who can review them,
   as the notice has them. Another's message says neither. The newest read
   of the status that lists a message, of the room or of one of its
   threads, decides whether it is offered, on
   the card and on the notice alike, and what the notice says of it: its
   lines, its hint and its button come from that one read. An older read of
   a thread does not keep an offer that a newer read of the room no longer
   makes, nor the notice's own older read a line or an offer that a newer
   read of a thread changed. A reply in a thread is offered in its thread.
   The room's timeline does not show the reply and cannot send it again, so
   the room's notice names the Agent and says to open the thread.

   It is never pressed by the program. Two devices of one person would each
   send it, and one message would become two runs.

   What is sent is the message as its sender last edited it, read from the
   room as it is shown; it is never taken from the stored first version. When
   the new message cannot be sent now (the message is not yet readable, the
   room's encryption is not confirmed, the Agent's device is not ready, or
   these steps are not all done within 30 seconds of the press), the room
   says to try again in a moment and offers it again. A message that its
   timeline has not loaded can be sent once it is, which waiting does not
   bring about: the room says to scroll to the message to send it again,
   and offers it again.
   A message that was removed cannot be sent again: the server does not learn
   of a removal, so it is offered until its sender presses once, and the room
   then says that it can no longer be sent and stops offering it until the
   app starts again. Nothing is put back into the composer, where the text
   would address every Agent it first did.

   One click sends once to each Agent: a message that was sent again to an
   Agent is not offered for that Agent again by this window, also after the
   room was left and opened again. The new message names the one it was
   sent for and the Agents it was sent to (`org.hagency.sent_again` in its
   content, encrypted with the rest in an encrypted room); one that names
   no Agents, as one sent before new messages named them, is read as sent
   to every Agent. A window that does not read the Agents, as one from
   before them, reads a new message that names them as sent to every Agent
   too: it offers less than it could, never a second copy. Every device of
   its sender reads those names from the sender's own messages: from each
   one the room's timeline, or a thread's, holds when it is opened, from each
   one that arrives later, and, for a new message that has not left the
   device yet, from the device's send queue, which keeps it across a
   restart. A device that has not read the new message (it did not load
   it, cannot decrypt it yet, or read the room only after the new message
   was removed) offers the first one again until the server lists it as
   sent again (below); the new message stands in the room for its sender
   to see. A new message that waits in the send queue
   keeps the first one from being offered for its Agents while it waits:
   one that failed for good waits there as any message of its sender's
   that failed, to be retried or cancelled. Once its sending is cancelled
   on its device before it left, or it is edited so that it no longer names
   the first one, that window offers the first one again where the status
   offers it.

   The device keeps what it read apart from what was pressed on it. A press
   whose new message could not be sent now ("try again in a moment", or
   "scroll to the message") is forgotten for the Agents it was for, and the
   first message is offered for them again, unless the device has read a
   new message sent for it to them, from another device or an earlier
   press: a new message it read is never forgotten that way. A timeline
   offers nothing until it has read the new messages it starts with and
   those in the send queue, and until the room list has taken in its first
   sync since the app started. The send queue forgets a new message once
   the server has it, and only then stores it with the room's messages: one
   that the app stopped between the two, or could not store, is in neither
   place until a sync brings it. The first sync brings it while it is among
   the room's newest messages; one with more messages after it than that
   sync returns is a new message the timeline has not loaded (Known
   bounds). So neither a restart nor opening a room or a thread shows an
   offer that a new message the device already has, or that the first sync
   brings, would withdraw a moment later; only between the room list taking
   in that sync and the timeline reading it can such an offer show, for
   that moment. A new message that reaches the device later, as one that
   another device sent while this one slept reaches it with the first sync
   after the wake, withdraws an offer already shown; a press before it
   arrives sends a second one. A message is offered only while the
   timeline its new message would stand in is read: one of the room's own
   timeline only while that timeline is, also where its thread is open, and
   a reply in a thread only while its thread is.

   The server does not read that name; in an encrypted room it could not,
   because the name is inside the encrypted content. So once the new
   message's send has returned its event ID, the device that sent it tells
   the server which message it was sent again for, and to which Agents
   (`approvals/sent-again`, since server #122). The server keeps one
   record for a message and an Agent, with the first new message's ID, for
   good (it deletes none), and then lists the message on its sender's rows
   as sent again (`sentAgain`): not offered, and without saying why. The
   card and the notice then say that the message was sent again to that
   Agent and offer nothing for it, on every device of the sender, also one
   that never loaded the new message; its owner and anyone else read no
   change. A device that gets no answer asks again, after a pause that
   doubles from 5 seconds to at most 5 minutes, while the app runs; one
   whose account session ends tells the server at the next read of the new
   message, and one refused for its sign-in or its access tells it after a
   restart.
   After a restart, the device tells the server again of each new message
   of its sender that a timeline reads, which changes nothing the server
   keeps. A server without the record (`404`), and an owner's service from
   before it, keep only the name, as before, and nothing more is sent to
   them in that account session; a refusal (`400`) is a fault of the
   app's, and is logged. A new message that names no Agents is not told
   of. Until the server has the record, and on a server without it, an
   operator cannot tell a message sent again from a new request.

   The server cannot tell for which of the room's Agents an encrypted
   message is: it keeps a record of the message for each Agent that could
   take it, and lists it as a row whose addressing it does not know
   (`state: "addressing_unknown"`, not offered). The row carries the row it
   would be if the message were for that Agent (`ifMentioned`: its state,
   reason, end and why it is not offered), the offer it would make then
   (`canSendAgainIfMentioned`), and how to tell (`addressing`). The Desktop
   tells from the message as its timeline decrypted it, by the rule by
   which the Agent's computer takes a message: one function of the
   `hagency` library (`encrypted_requests`), which both call. Only a
   request can be for an Agent: a text message (`m.text`; not an image or
   a file, also with a caption, nor a notice or an emote), not an edit,
   whose body is not blank and is at most 64 KiB, and whose sender Megolm
   authenticates from a device linked to that sender. A device its owner
   has not cross-signed is linked; an unknown device, a key from an
   insecure source, a mismatched sender and a verification violation are
   not. Each device judges the sender's device by what it knows itself,
   and after an edit the Desktop's timeline holds the edit's device, of the
   same sender. Where the two judge differently, the row reads as the
   Desktop judges until the Agent's computer reads the message; a message
   the computer does not take is then no longer listed. For `"mention"`, a
   request is for the Agent when its `m.mentions` names the Agent. For
   `"mention_or_direct"`, which the server writes when the sender manages
   the Agent in its pool's room, it is for the Agent also when the room's
   joined and invited members are only the sender, who has joined, the Agent
   and the Hagency service of the Agent's server (`_hagency_service`): the
   rule by which the Agent's computer takes such a message without a
   mention. These are the members now, not those when the message was
   written, as the Agent's computer reads them too: the server answers it
   from the room's current members. The cost is that a member's departure
   can make a message one for the Agent. The manager writes "Bob, lunch?"
   in a room with Bob and the Agent while the Agent's computer is away, and
   Bob leaves. If the computer reads the message after that, within its 24
   hours, the Agent takes it; if its 24 hours ended first, it is described
   and offered as a message for the Agent, and runs if the manager sends it
   again. The members are read only for a room of at most three, and read
   again after 30 seconds. A message for the Agent is described and offered
   as that row is, on the card and on the notice alike. For another Agent,
   and while the timeline has not loaded or decrypted the message, nothing
   is said of the Agent and nothing is offered for it; nor for an
   `addressing` the Desktop does not know, nor for a row without the Agent's
   Matrix ID, whose mention cannot be checked. A message that is for none of
   its Agents, as one that mentions nobody or only people, says nothing, and
   the notice describes the newest message before it that says something. A
   reply in a thread is read by its thread's timeline, which runs once the
   thread is opened: until then the room's notice says nothing of it. The
   mentions are those of the message as it was sent: an edit does not change
   whom it is for. A Desktop from before these rows does not know the state
   and shows nothing for them.

A server that does not yet describe each Agent of a message is read as it
always was: one line from the message's first row, in the words each state
always had, and no "Send again".

## What is left open

Whether a message whose process ended before its turn began should be run
again without anyone asking. The owner's policy says that what is confirmed
not to have run is run again. For a start that never happened it is: a
message has its first attempt and at most three more. Without option A,
three kinds of start are not tried again and end the message, as the
server's document says: one whose process reported and then ended before it
was given the message, any start of an Agent with an applied budget, and any
start on a computer whose daemon does not ask for retries. Work that a
process was given and accepted, and whose process then ended before the turn
began, is not run again either. Server #119 added two more ends: a start its
computer does not report on in time ends its message as never started, and a
message waiting when its Agent's executor ledger is replaced ends at once.
Their sender can send any of these messages again. Work that a process
accepted and never begins, as one that waits for a room key that never
arrives, holds its message, and the Agent's later messages, for that
message's 24 hours at most: the first step of its process after them gives
the work up, a work poll since server #120, and since server #121 also
either start route (the plain one and the one with context) and the renewal
of the process's activity lease. The message then reads as expired
(`event_expired`), which its sender can send again.

Option A, which the owner chose, is implemented in Desktop #249 and
server #102. It runs such a message again, whether or not its process had
been given it:

- The daemon opts in. Each demand start, poll, recover and block request
  says `reoffers` while the server lists demand retries and the re-offer
  (`shared-demand-retry-v2`). The server lists the re-offer only while its
  operator has switched it on; it is off unless configured. A start is
  always sent with the bytes it was first prepared with.
- The daemon sends the stop of such a process as a request for the
  message's next retry, with its evidence that the process stopped. The
  server opens a retry only at that request, and decides by its own record
  of the turn's start: work whose turn it never recorded it takes back from
  the process and shows the retry; the stop of a turn it recorded leaves
  the message with that process. When the server shows the retry, the
  daemon releases its binding of the work and starts the retry.
- The server's decision rests on one premise about the computer: it begins
  a turn only for a record of the start made by this attempt's own asks,
  a start that the server recorded for this work under this process's
  activity lease. The daemon takes an answer that says the record was made
  now (`newlyStarted`). Where a start is asked again within its process
  (Desktop #270), it also takes an answer for a record made earlier, but
  only after an ask of the same attempt got no answer, as nothing else can
  have made that record. The daemon meets this in three places. The
  start step of shared execution (`context_io::start`, and the
  same step for an Agent with a budget) asks only with the attempt that
  the store gives out once per work, after it has saved that the start was
  asked for. The attempt lives only in the memory of the process that
  holds it. The store's issue of a shared call (`issue_shared_call`) takes
  an answer by one rule, the same for a first process and a successor: it
  must be for the same work and the same activity lease, and say that the
  record was made now, or, with #270, follow an unanswered ask of the same
  attempt. The store saves the answer before it hands the call back. The
  issued call (`SharedCallCustody`) is the only thing that sends a turn's
  text to the CLI, for Codex, Claude and Octos alike. Any other answer, or
  no answer at all, therefore leaves the call unissued: nothing reaches the
  CLI, and the work's outcome stays unknown. A store test reads the
  sources and fails when any of this changes.
- For work the process had been given, this takes a second binding of one
  message on both sides. Each side keeps the first binding as a released
  copy, and released work is never bound again.
- A message that waits for its retry ends if the daemon does not come back
  for it in time: 3 minutes after the later of the end of the grace before
  its first process is given up and the daemon's first request to run it
  again. Its block payload then says `retry_lapsed`. A message given back
  keeps its 24 hours, counted from its arrival, and they come first: one
  whose 24 hours are over gets no retry and reads as expired
  (`event_expired`), and the work of a retry that is still not begun at
  that time is given up as any other (server #120) and never given back.
  A message ends once, by its first end.
- A retry the daemon prepares while the server no longer lists the
  re-offer goes out without `reoffers`, and the message's later stops are
  reported as before.
- A message whose sender has recorded that they sent it again to the
  Agent (rule 6, `approvals/sent-again`) is never given back or run
  again, as its copy runs instead. The server reads the record at each
  step of option A:
  - at the fence of the process that holds the message, it gives nothing
    back (`release_terms`);
  - at the daemon's request for a retry, it opens none and ends the
    message (`head_changed`, block payload `retry_not_requested`);
  - a message given back, or with a retry offered, before the record was
    made ends the same way at the daemon's next read, and a start of its
    retry is refused (`shared_demand_not_current`).

  The daemon reads only the state, `head_changed`, and keeps it as the
  message's end, as it keeps any other. The cause is in the server's
  block, and the chat status names it (`endReason` `retry_not_requested`).
- An Agent with an applied budget keeps the behaviour of main: the server
  takes nothing back from it, and the daemon asks for no retry for it.
  A message given back before the budget was applied ends at the first
  write that reaches it after the budget, as the budget queue ends it.
  That write may be any of these:

  - the budget queue;
  - the daemon's request for its retry;
  - a demand poll or recover;
  - the sweep at the bound of its wait.

  The message gets no block and reads as its intake, `blocked`, in the
  answer to the retry request as in every read. No retry is opened, and a
  start of its retry is refused (`shared_budget_execution_required`). The
  chat status reads it as `blocked`, with reason `head_changed` and
  `endReason` `budget_applied`.
  The daemon keeps `blocked` as the message's end, as it keeps `expired`
  and `cancelled`. So the message holds none of the Agent's later
  messages, a retry start saved for it gives its place back, and none of
  its starts is sent again.

For every message that option A does not run again, "Send again" is what
the sender has.

## Known bounds

- The steps of a computer's worker pass run one after another, so a start
  that waits for its first report holds every later step for at most the
  command's start window (30 seconds).
- A start the server refused for a message it still offers keeps its place,
  and the Agent's later messages wait behind that message, until it ends: at
  the latest when it has waited a day, or when the allowance period turns.
  A start refused for the Agent's applied budget is the one exception: it
  gives its place back at once (rule 3).
- An Agent with an applied budget can also be started for no message, after
  the process it follows. No message's end shows that the server will never
  make such a start, and the server keeps no record of one it refused, so
  it never gives its place back. The daemon makes no such start: the one
  function that asks for one is built into tests only. If one were made
  and refused, every later message after the same process would wait for
  as long as the Agent's reservation lasts. Only the end of the
  reservation, or the same start sent again and made, would end the wait;
  there is no other way out.
- A host before Desktop #304, 0.5.0-rc.19 included, reads every
  `cancelled` end as an owner's Stop (rule 3). When a message ends so
  because its room no longer holds the Agent, the Agent stops on that host:
  its turns in every room end, and it takes no later message until the
  owner presses Stop and Run again. Hosts are upgraded before pooled Agents
  are removed from rooms.
- A reader who did not send a message that arrived while its Agent was
  stopped keeps reading that the Agent is paused after it runs again, in
  an encrypted room as in a plain one (rule 5).
- A message is offered while a read of the room's status lists it. Each
  read has a scope, the room or one of its threads, and lists the 16
  newest messages its reader is shown there, each with a row for every one
  of its Agents: the reader's own messages and every message to an Agent
  whose computer is the reader's. In an encrypted room, the messages whose
  addressing the server does not know (`addressing_unknown`) count too,
  also those for no Agent, which the Desktop does not show, and, for the 7
  days the server keeps such a row, those whose 24 hours ended before a
  computer read them. The cut
  falls between messages, so a message is never listed, nor offered, for
  only some of its Agents. A message that ended without a turn is no
  longer offered by a read of its scope once 16 newer messages stand above
  it there, which for the owner of a busy Agent can be soon. A read that
  does not list a message says nothing of it, so an offer that a read of
  another scope made (a thread's read lists the message its thread starts
  from) stays until a read lists the message again. The computer of an
  Agent that runs reads such a message, and so settles whom it is for, for
  as long as the server keeps the row, 7 days at most (server #122): once
  that computer is back, of its Agent's rows only those of messages for
  the Agent stay listed. Messages whose rows are all candidates no
  computer may ever read (Agent not running when they arrived, stopped
  since, or reservation fenced for good) take no place among the 16; the
  server lists the newest 16 of them besides, so a read lists at most 32
  messages (server #127). Cost: a message about a stopped Agent alone is
  listed only while among the newest 16 of those; one a running Agent's
  computer cannot decrypt keeps its place for its 7 days. Such a message,
  and those whose Agent's computer is away, take places, and can push a
  message for another Agent out of the room's read. When the reader sent
  that message, the Desktop then reads its own scope (`executionThread`:
  its event ID), and its card offers it, says it was sent again, says why
  it is not offered, or says that its outcome is unknown, with its review
  (rule 6). Another's message is not read so: only its sender is offered
  a message or told why not, and of another's message a reader is shown
  only the rows of Agents whose computer is the
  reader's, which its card does not show. The own scope of a message is
  the message alone, which lists it while the server keeps a row of it;
  that of a thread's root is its whole thread, which, as a read of that
  thread does, no longer lists the root once 16 newer messages there push
  it out. The Desktop reads so while the room's read lists 16 messages or
  more and lists messages that say nothing here: for as many of them, the
  newest of the reader's messages that a timeline of the Desktop has
  loaded, that are for an Agent, and that no read of the room or of one of
  its threads lists. The rows do not say which messages take places, so a
  read counts as full also when fewer than 16 of its messages do: the
  Desktop then reads, in their own scope, messages that the read leaves
  out for another reason, as one about a stopped Agent alone past the
  newest 16 of those. These reads are bounded as the others are (below).
  An Agent is one that a row of the room has named since the account's
  reads began in this run of the app (the first 64 of each room; a change
  of account forgets them), or one that the message mentions by an
  Agent's Matrix ID (`@_hagency_agt_…`), so a message for an Agent is
  found also after a restart, when no read since has named that Agent. A
  reply in a thread is not read so: the server lists it in its thread's
  scope, not in its own, and the Desktop loads a reply only while its
  thread is open, whose notice reads that scope; a reply that 16 newer
  messages of its thread push out of that read is not listed. Each
  message is read at most once in 30 seconds, and no more once its rows
  there are final: for each of its Agents, the Agent replied, its run
  began and failed, or the message was sent again to it. A run whose
  outcome is unknown, and a reply whose delivery is, are read on: the
  server can still learn their outcome, from a result recorded late or a
  delivery confirmed. A message whose own scope listed nothing
  is not read so again, and takes no place of another, until a read of
  the room or of a thread lists it: one the server keeps no row of, as
  one whose rows' 7 days are over, or a root pushed out of its thread's
  read. Cost: a message that the server had not taken in yet when its own
  scope was read waits for a read of the room to list it. No more
  messages are read at a time than the room's read lists that say nothing
  here, 32 at most. A server that cannot narrow a read to a scope is not
  asked. The notice speaks of the messages its own read lists.
- A run card says what the Agent's computer last edited into it. That
  computer saves the card's end before it reports the run, but publishes it
  on its own, so the status can say first how the run ended. A computer that
  is away when its run ends, as when its lease lapsed while it slept or was
  cut off, edits the card once it is back. One whose Agent device is revoked
  first edits it with the Agent's newer device on that computer, once that
  device is in use there (Desktop #303); one that never comes back, or where
  the Agent gets no newer device, never does. On the Desktop of the
  message's sender, a card that still says the run goes on shows the end
  that the message's status implies, with no input: a run that failed
  failed, or stopped when the card says it is stopping; one whose reply was
  delivered completed, and shows no card, as a run that completed does; and
  one whose outcome is unknown, or whose reply's delivery is, went offline.
  A reply that waits for delivery says nothing yet. The Desktop keeps that
  end in memory from the read that says it, whether the card is on screen or
  not (a card that arrives after that read takes it from the next read that
  lists the message, or when it is drawn while one does), also when no read
  lists the message any more (16 newer messages that say something here push
  it out of the room's read) and when a later row no longer says it, as when
  a run whose outcome was unknown records its result late. Nothing is
  written to the card: an edit of the Agent's that ends the run shows as it
  says, and one that says the run goes on shows so until a read says again
  how it ended. While the card shows such an end, an action of the sender's
  that has no receipt reads as unconfirmed, as the Agent's end would have
  it; and the notice reads a run that failed while its card says it is
  stopping as stopped, as the card does. After a restart the card says the
  run goes on until a read lists the message again, or, when none does,
  until the computer is back. Every other reader's card says the run goes on
  until the computer is back: only the sender is shown this change, as the
  status shows the message's row to no other reader but the owner of the
  Agent's computer.
- What a device knows of messages sent again is kept for 1024 entries,
  one for each message and Agent it was sent again to. Past that, the
  oldest entries of rooms of which no timeline is read on the device are
  dropped; a room with a timeline that is read keeps all of its entries,
  so the record grows past 1024 only by the entries of the rooms whose
  timelines the device keeps (16 timelines at most, a room's
  own and its threads' together). A room offers nothing
  until a timeline of it has read its new messages again, so a dropped
  entry comes back from the timeline or the send queue before its first
  message can be offered. What does not come back is a new message that
  the timeline does not load, as on a device that never loaded it, and a
  message that could no longer be sent: it is offered again, and says so
  again when pressed. The first is offered no more once the server lists
  its message as sent again (rule 6).
- A computer whose clock is ahead holds what its clock leaves of each lease
  (Desktop #243 and #251), and renews it by rule 2 before that runs out. Only
  a clock ahead by the whole lease loses it, and every process then ends at
  its first lease. After a sleep through a lease's end, the turn ends within
  a second of waking (plus up to three seconds while a Claude turn is
  interrupted), whether or not the server answers, unless a step's request
  was under way across the sleep (below). Every wait of a running turn
  under the lease looks at the wall clock when it begins and once a second
  after; the waits before a turn starts last only as long as the start's own
  requests (below). Without these looks, a running turn's timers, which count
  only awake time, first fired at the next renewal moment, up to ten seconds
  later. The lease's end on the wall clock is its end in this computer's
  terms (rule 4), so that a clock behind the server's, which reads the
  stated end late by as much as it is behind, does not hold the lease past
  the server's end after a sleep. The answer that grants a lease is read
  into that end in one place, which every driver goes through
  (`io::lease_end`, Desktop #299), and every step below and the store's
  commit gate read that one end. Before, after a sleep that went past the
  end by less than the clock was behind, a turn ran on, and the store took
  its records, until the server refused its next renewal or, while no
  answer came, until its counted end. This is the one place where the wall
  clock at the request's send is reconstructed rather than recorded: it is
  taken as it reads when the answer is read, less the awake time since the
  request went out. Recorded, it would be carried beside the send's moment
  through every driver, from the claim on. A sleep while that request was
  under way is therefore not seen: on a clock behind the server's, the end
  then lies up to that sleep past the server's, and never past the end the
  server stated. On every driver, the lease
  is first read on the wall clock by every step that asks the server under
  it: its proof and renewal, the check of a room call, the scope of the idle
  pass of a turn with owner approvals, an approval's registration and
  reading, a tool's permission, the delivery of a run message, and the
  opening of the provider thread. It is also read first for every run
  control, question and answer that the host passes between the room and
  the turn. Each is refused once that clock has ended
  the lease. If the computer slept while such a request was under way, that
  request finishes first (it gives up after 15 seconds), and the next one is
  refused. A renewal is the exception: the wall clock is read beside it each
  second, and one under way across a sleep gives up within a second of
  waking. From the wall-clock end on, the store refuses its records, those
  queued under an earlier proof included (the commit gate).
- A lapsed activity lease is not revived. A process whose activity lease ran
  out is ended, and a renewal that gets no answer, or that the server cannot
  check against Matrix, is asked again until the lease ends (rule 3). So a
  stall of the server, of its view of Matrix or of the path to it that
  outlasts the lead the lease had when the stall began ends the pooled
  processes it covers. The lease follows the window and is renewed when it
  has lost 10 seconds (rule 2), so that lead is the window less about 10
  seconds: about 20 seconds under the default window of 30 seconds, and about
  110 seconds under a 120-second window. A renewal that hangs uses up to 17
  seconds of it (below). The server's document has the same bound ("A lapsed
  lease is not revived").
- An Agent's execution lease is counted from its request with the date of the
  answer that grants it (Desktop #246). Only an answer without a date, behind
  a proxy that drops it, still leaves the wall clock as the only witness, and
  on a computer whose clock is behind it reads the lease as longer than the
  server gave it. Behind such a proxy, from a server whose answers carry no
  time in their body, every proof is held to 30 seconds from its request
  (rule 4), while every renewal asks for the longer window, so the end the
  server keeps for the session lies up to that window ahead. The server
  cuts each lease to the session's end, so the lease
  asked for after a renewal of the session reads as what is left of that
  end, plus however far the clock is behind. A lease, and the
  authorization of a reply, read without the date are held no longer than the
  session's proof that was in hand when they were asked for. That proof is
  held to 30 seconds from its request: the server counts the window from when
  it handles the request, which is later. A proof that the owner's Matrix
  token cut shorter ends before that window, and on a clock behind it reads
  long; this computer knows no expiry of that token. The server never moves a
  session's end back, so such a renewal keeps the end the session had, or
  moves it on by less than the time that passed. Each proof read before
  places the session's end here no later than it lies: the end the server
  stated for it moves on as far as the server's clock does, and this
  computer's monotonic clock runs alike between sleeps. A renewal is
  therefore held to where the read that places the end the latest places the
  end this renewal states, when that lies before its own end: always when
  the stated end has not moved on since that read, and otherwise when it lies
  before by more than that read's request took, plus 2 seconds for the second
  a date rounds away and the readings' milliseconds (Desktop #279, #284): the
  server counted that read's window at some moment between its request and its
  answer. A read that places the end more than 2 seconds earlier than that one
  does is not read against: after an answer that lost its date while the
  server granted the longer window, the renewals after it are read against the
  dated read before it, and keep their 30 seconds. Before (#279), each renewal
  was read against the one just before it, so every proof after such an answer
  was held to that answer's 30 seconds while the server kept the end it had
  given: for about a minute the host had no proof, every lease cut to it
  ended, and owned Agents stopped as not authorized. That followed every
  switch to undated answers, and, since every session started as if dated,
  every sign-in and restore. A stated end that moved on by less than the time
  that passed, by no more than 2 seconds plus what the request of the read
  before took, is not held: such a proof, and the ones held to it, can end
  here up to that much after the server's session. A token's expiry moves the
  end on so once, at the first renewal after that expiry came within the
  window. A sleep of this computer between two reads, seen as the wall clock
  running on by more than 2 seconds beyond the monotonic clock, leaves the
  earlier read nothing to say of the later one (#284): the server's clock ran
  on while the monotonic clock stood still. A session on this computer's own
  token is held to that token's expiry as well, counted from its answer. So
  each proof after the first one of a process, or after a sleep, ends here no
  later than the server's session does (the first is the next point), the
  lease ends here first, and no other device of the owner can take it over
  while this one still runs the Agent. A renewal whose stated end did not
  move is held to where the read before places it. Before (#284) that read was
  placed from its request alone: a renewal that reached the server faster than
  the one before, by more than 2 seconds, was held short by the difference,
  and so was each proof held to it after it. On a loaded machine a sign-in's
  grant or a restore's renewal that was slow to reach the server so left the
  proofs after it seconds short of 30 seconds from their requests. A lease
  that reads longer than was asked is also held to what was asked, counted
  from its request: the server counted no more than that, from when it handled
  the request, which is later. So it is refused for nothing, and behind such a
  proxy the run goes on however far the clock is behind. A reply's
  authorization asks for no length; one read without the date is held the same
  way to the longest the server issues, 30 seconds from its request, and is
  refused for nothing too (#279). Before, one that read longer than 60 seconds
  was refused as `execution_clock_behind`, which ended the run.
- The first proof a process reads on the owner's Matrix token, when it
  opens the shared sign-in or resumes it, has no proof before it to be held
  to. If that token has less than the window left, behind a proxy that
  drops the date and on a clock behind by some time, that proof, and the
  leases and reply authorizations held to it, can end here after the
  server's session: by the clock's lag at most, and by no more than the
  window less what the token had left. That happens once: the renewals
  after it are held to that proof, and the token is refreshed when it has
  20 seconds left by that reading. Until then, another device of the owner
  could take over a lease that this one still holds. The first proof read
  after a sleep of this computer is read the same way. Such a first proof
  can also place the session's end too early, by as much as the server's
  session had more than 30 seconds left: when a process before it, or this
  one before the sleep, was granted the longer window by a dated answer and
  the answers have lost the date since. Every renewal after it asks for the
  longer window too (rule 4), so the end the server states moves on with
  its clock, and each proof is held to 30 seconds from its request again:
  the early end costs nothing. Before (Desktop #291), the renewals after an
  undated answer asked for 30 seconds, the server kept the end it had
  given, each proof was held to the first one's end, and from there on to
  where the first one placed the session's end, a minute and a half before
  the server placed it. From 30 seconds after the first undated renewal
  this computer held no proof until an answer carried the date again, the
  computer slept again or the process restarted: owned Agents stopped as
  not authorized, running pooled turns lost their leases and were fenced
  for good, and nothing new started. The same still happens when the server
  grants less than its session has left: after its configured window was
  lowered while a longer end it gave still stands. A renewal whose answer
  states that end again is held to the proof before it, itself held to 30
  seconds from its request, and every proof from there on ends here short of
  the server's end by what the session had left beyond those 30 seconds. That
  carries on after the server's clock has passed that end: the end it states
  then moves on as its clock does, and each proof by as much. It happens to a
  computer that keeps running as well as to one that restarts or wakes: from
  30 seconds after the request of that proof before, it holds no proof until
  an answer carries the server's time, or until it sleeps or restarts once
  that end has passed. Behind a proxy that drops the date, lower the window
  only with no computer of the owner's hosting, or when the server puts its
  time in the body of its answers. A server that does (rule 4) has no such
  gap: every proof is read with its time.
- Without the date a clock ahead is read from the round trip: a proof that
  this computer's clock reads as over by more than the request took and 2
  seconds more. That shows the clock ahead by more than 2 seconds plus what
  the proof had left when the server gave it: the whole window, unless the
  owner's token cut the proof shorter. The server's date shows no more than
  that either. It is read only from an answer that says it was not stored
  (`Cache-Control: no-store`, no age but 0): a stored answer may be old, and
  its proof over for that alone. Behind a proxy that strips that header as
  well, a clock ahead by the whole window is not named: the renewal reads
  as `authorization_time_window_unavailable` and is asked again, and the
  Agents stop as their leases run out, without the clock being named. A
  clock ahead by less than the window cuts each proof short by its lead,
  and without the date nothing says so.
- A computer whose clock is behind takes the commands of its managed Agents
  for the whole of their delivery: none waits for this computer's clock to
  reach the time the server issued it (rule 4), so a pooled Agent's work
  does not depend on how far the clock is behind. Two commands still wait
  for this computer's clock to reach the start of a period, which the
  owner's calendar sets: the renewal of an Agent's period, which the store
  refuses until then (`management_access_required`), and a new Agent's
  reservation under a pool's renewal, which waits without being saved
  (`management_capacity`). The server offers each again, and the store
  takes it then. On a clock behind by some seconds, the new period begins
  here that many seconds late, plus the time until the command is offered
  again. Both commands live until their period ends, a reservation outside
  an owner's calendar for 7 days at most, so the wait loses neither. A
  reservation under an amendment that this computer took before its clock
  stepped back waits the same way. A step back of this clock across a
  period's start does two more things until the clock reaches that start
  again: the store refuses the starts of an Agent reserved in that period
  (`management_access_required`), and it refuses a raise of that Agent's
  budget for good (`authority_changed`).
- The coordinator protocol's approvals, of a project or of an Agent, and
  its top-ups are decided by the Palpo contract crate this Desktop pins
  (`palpo-hagency-contract`). That crate still refuses a command while its
  issue time is ahead of this computer's clock, and the store saves the
  refusal as the command's outcome (`authority_changed`). Nothing but its
  delegation's end bounds how long such a command lives. This costs
  nothing today: no route of this Desktop delivers the coordinator
  protocol's commands, and only the store's tests call it. Once a route
  does, a command issued by a clock ahead of this one and delivered within
  that lead is refused for good, until the crate changes.
- An Agent's execution lease that its daemon did not release stays with
  that daemon for up to 120 seconds from its last renewal. The same device
  under the same sign-in takes it back at once. Another device, or this one
  after a new sign-in, has to wait for it: a room's restore waits up to 125
  seconds, and a daemon that stops sends its release up to four times
  within 15 seconds while it gets no answer (Desktop #246).
- The start of a turn is asked again only before the latest moment of the
  lease's renewal, which no driver makes while the start is asked. The
  renewal is made first when it falls due within 8 seconds, and under a
  window of 30 seconds the renewed lease then leaves the asks 5 to 10
  seconds, less that renewal's round trip and the step that begins the
  start. A lease ends with the session's proof, which a step takes up to 5
  seconds after the proof's renewal under a shared Matrix session, and up
  to 20 under the host's own token. So the renewed lease lasts 25 to 30
  seconds, or 10 to 30, and its next renewal is due at the latest 5 to 10
  seconds after its grant: a lease of 30 seconds leaves 10, one of 21 to 25
  leaves 5, one of 20 leaves 10 again, and one of 10 leaves 5. Asks that
  each come back at once fit four times in 10 seconds; in 5 they fit three
  times, or twice when the round trips before them take a second or more.
  A first ask that waits out its 15-second timeout gets no second ask at
  either end, since that would need 17 seconds, and its message stays
  unknown. What differs is what the lease has left when the ask times out:
  15 seconds under a 30-second lease, 10 under a 25-second one, and
  nothing under a 10-second one, whose end ends the run during the ask
  (`shared_execution_expired`). A lease shorter than 20 seconds for
  another reason, a proof kept while its renewal gets no answer, a token
  about to expire or a clock that is ahead, leaves the asks half its length
  at most. Under a 120-second window the asks have their whole 20 seconds,
  and a first ask that times out is followed by another.
- A request to the server is given up after 15 seconds, 10 of them for
  connecting, whatever the window. A renewal that hangs that long, and the
  2 seconds before it is asked again, use 17 seconds of its lease: a
  30-second lease renewed with 20 seconds left has 3 seconds for one more
  try, and a lease of 20 seconds or less, renewed half-way through, has
  none; under a 120-second window about six tries fit. The window is the
  tolerance for a server that does not answer; the timeouts are not scaled
  to it.
- The daemon keeps at most 16 local sessions, each used again while 30 of its
  60 seconds are left, and its bridge serves at most 64 managers.
- The daemon's store only moves forward. Every store migration raises the
  store's schema version, and a build that finds a newer store than it knows
  refuses to open it ("state format is corrupt or newer than this
  binary"): no Agent on that computer runs again until a build at least as
  new is installed. A host is rolled back by a newer build that undoes the
  change, never by installing an older one. A store migration has two
  numbers: the one its file name starts with, which pull requests use, and
  the schema version it raises the store to, which the store's messages
  use ("store migration N" below). They need not be equal, and for the
  recent migrations the file's number is two higher; this record gives
  both. #252's, #256's and #259's place records (files 116, 117 and 118,
  schema versions 114, 115 and 116) are such steps, and so are #249's
  released bindings (file 119, schema version 117). A store migration is
  known by its file name and the SHA-256 of its SQL, not by its number
  alone. The store records both for each migration it runs, and every
  start compares them with the build's own list. A store that ran another
  build's migration of the same schema version, such as an earlier
  draft's, is refused by name ("store migration N was made by another
  build") before any later migration runs over it.
  A store from before these records takes the build's own for the versions
  it has, once: released builds come from the main branch, where a
  migration's number, name and SQL never change once it lands. A store
  that a draft build migrated must not be opened by a later release. Since
  Desktop #261 the release refuses it by name wherever the draft's step
  differs from its own, and no Agent on that computer runs until the store
  is replaced. A store migrated by a draft build from before #261 has no
  records and cannot be told apart: the release takes its own steps for
  the draft's. A build from a draft pull request therefore runs only on a
  daemon home made for it and thrown away afterwards.

## Bringing a longer window into service

The window is a longer end, so the server's rule of readers before writers
applies: it is granted only to a computer that can hold it. Every renewal of
the session asks for the window under two headers, with the same value, two
minutes: `x-hagency-authorization-window-v2-ms` and the older
`x-hagency-authorization-window-ms`. Sending the v2 header also says that
the computer keeps one local session for each server session, as every
build since Desktop #239 does. A build that makes one local session per
call reaches its limit of 16 under a longer window and refuses its own
calls, so a server that knows the v2 header grants more than 30 seconds
only to a renewal that carries it. A server from before that change reads
the older header and grants the window to it; this build still sends it for
that reason.

- A computer that does not send the v2 header (0.5.0-rc.19, and every build
  before this change) is granted the default window, 30 seconds, by a
  server that knows the v2 header, whatever window that server is
  configured to grant. It runs as it did before the window was raised.
- The server's change and this one can land in either order, and neither
  order grants the window to a computer that cannot hold it. This change
  alone changes nothing: a server without the server's change reads the
  older header as before. The server's change alone changes nothing for a
  build that sends the v2 header. A build from Desktop #239 up to this
  change, none of which was released, shares its local session but does
  not say so, and is granted 30 seconds by such a server until it is
  updated.
- The window is raised, in the server's configuration, only on a server
  that has the change; until then a computer that still makes one local
  session per call would be granted it too. It takes effect as each
  session is next renewed, for each computer that sends the v2 header.
  Lowering it again shortens nothing that was given (the server's rule 2).
  Behind a proxy that drops the date, from a server that does not put its
  time in the body of its answers, lower it only while no computer of an
  owner with a longer end is hosting: a computer that renews against such
  an end holds no proof until an answer carries the server's time, or until
  it sleeps or restarts once that end has passed (Known bounds).

## State

"Implemented" means merged into the main branch. Which release carries a
point is in the release notes. Pull requests named "in review" are open.

| Point | State |
|---|---|
| 2. Token refresh ahead of the expiry; one local session shared between calls | implemented |
| 2. One renewal moment for the activity lease, in all five drivers | implemented (Desktop #243 and #251) |
| 3. A step before the turn that this process's own renewal got refused is asked again under the later epoch | implemented (Desktop #251); when the renewal's answer comes after the step's gap, within the lease the step was asked under, implemented (Desktop #276) |
| 5, 6. The notice names the Agent and offers "Send again", and so does each message that can be sent again | implemented (Desktop #244, #245, #248; server #99); the name and the button need a server whose status names the Agent of each row and says whether the message can be sent again |
| 3. Three classes of failure | implemented (Desktop #242, #247; an owned Agent's steps and the session's renewal: #246). The server's list of the 503 answers that are decisions is pinned by tests (server #101) |
| 3. A refused start gives its place back when its message ends | implemented (Desktop #252); for an Agent with an applied budget, implemented (Desktop #256) |
| 3. A message whose process ended before its turn began is run again (option A, "What is left open") | implemented (Desktop #249, server #102); the server offers it only while its operator switches it on (`enable_shared_demand_reoffers`), off unless configured |
| 3. No new start in the protocol before the budget for an Agent with an applied budget; a start the server refused for that budget gives its place back at once | implemented (Desktop #259) |
| 3. The start of a turn without an answer is asked again within its process, at most three more times; `newlyStarted: false` is taken only after an ask of the same attempt got no answer | implemented (Desktop #270); the server answers `newlyStarted: false` only for a start it recorded and refuses one of work that ended before it began (`shared_work_not_started`, server #120), which the daemon reads as decided |
| 1. Leases follow the server's lease | Agent execution leases do, and so do activity leases (Desktop #243, server #97). A session's end only grows, and an Agent is fenced only when its session is revoked (server #98, #103); each fence is recorded with its reason (server #100). What is offered keeps 30 seconds |
| 4. The wall clock only ends a lease early | implemented: none of these is refused for a clock behind. A ticket, a start window and every command of a managed Agent (Desktop #268; for a grant's period start and the coordinator protocol's own checks, Desktop #271); the activity lease (Desktop #243 and #251); the Agent execution lease, the authorization of an owned Agent's reply and the session's proof (Desktop #246). Two commands still wait for their period's start on this computer's clock: an Agent's period renewal, and a reservation under a pool's renewal (Known bounds). The coordinator protocol's approvals and top-ups, which no route of this Desktop delivers, are still refused while issued ahead of this clock (Known bounds) |
| 1. The window is asked for under the header that a server granting more than 30 seconds reads (`x-hagency-authorization-window-v2-ms`), and under the older one | implemented (Desktop #262, server #110); that server grants builds that send only the older header 30 seconds |
| 6. One click: a new message read on the device is kept apart from a press there, which a failure that another try can fix takes back; a timeline offers nothing before it has read the new messages it starts with and its send queue; the record keeps 1024 messages; the notice says why a message that ended without a turn is not offered | implemented (Desktop #263); the reasons need a server whose status sends `notOfferedBecause` (server #112) |
| 6. The review of original task records only for a reader who can read them; anyone else reads who can | implemented (Desktop #264, #267); needs a server whose status sends `viewerCanReview` (server #112) |
| 6. The notice says why a message held by the allowance is not offered after its end (`allowance_spent`), reads why a message is not offered before the end of a block on usage, and offers what the newest read offers; a message its timeline has not loaded says to scroll to it; a press has one 30-second deadline | implemented (Desktop #267); `allowance_spent` needs a server whose status sends it (server #119) |
| 6. One click per Agent: a new message names the Agents it was sent to, and its first message stays offered for the others; nothing is offered before the room list's first sync since the app started; the notice's lines, hint and button come from the newest read that lists its message; a line for an Agent that cannot take messages in the room now, which says that the message can be sent again if the Agent is reserved again (`agent_retired`; so worded since Desktop #277), and one for an allowance without periods (`allowance_spent_no_period`) | implemented (Desktop #273); the two lines need a server whose status sends those values (server #120) |
| 3, 4. A session's proof renewed without the server's date is held to 30 seconds from its request, and renewals asked for 30 seconds under both headers until a dated answer came (until Desktop #291); a clock ahead of the server's by the whole window is decided and named (`execution_clock_ahead`) at every step that needs the session's proof | implemented (Desktop #246) |
| 3, 4. A session asks for the longer window first only when the answers that made it carried the date (until Desktop #291); a renewal without the date is held to where the read that places the session's end the latest places it, so a longer end the server kept leaves no time without a proof, except after a sleep or a restart (until Desktop #291), and a request that reached the server late cuts no proof after it; an answer that came across a sleep is asked again, not decided as a clock ahead; a sign-in and a restore name a clock ahead (`execution_clock_ahead`) | implemented (Desktop #284) |
| 3, 4. Every renewal asks for the longer window, whatever the answers before it said of the server's clock, so a proof without the server's time after a sleep or a restart is held to 30 seconds from its request again; the server's time in the body of an answer (`observedAtMs`) is read in place of its date; a hold that leaves no proof is logged at info level; an owned Agent's run whose renewal was refused once its lease was over ends as `execution_lease_elapsed`; the daemon reads a failed opening of the owner by the one table first | implemented (Desktop #291); the time in the body needs a server that sends it (server #126), on the identity check too for a renewal to hold the longer window |
| 3, 4. Each change between proofs read with the server's time and without it is logged at info level, once, with the answer that lacked it and why | implemented (Desktop #294) |
| 4. The session's proof, an owned Agent's execution lease and its replies' authorizations are held on the wall clock to their end in this computer's terms, so that a clock behind the server's holds none of them past the server's end after a sleep | implemented (Desktop #294); the activity lease of a pooled turn and the store's commit gate since Desktop #299 |
| 3. An owned Agent's turn start is asked again with the same execution id while an ask decides nothing, and an answer that it is not new is taken only after an ask of the same process got no answer | implemented (Desktop #246) |
| 3, 4. A sign-in reads a proof without the date as a renewal does; an execution lease or a reply's authorization without the date is held to the session's proof, and a lease to what was asked, so no lease is refused for a clock behind; a renewal refused for a reason of the request ends the session once the proof in hand has ended; a run whose lease the wall clock ended early is named (`execution_lease_elapsed`) | implemented (Desktop #246) |
| 3, 4. Without the server's date: a reply's authorization is held to 30 seconds from its request and to the session's proof, and nothing is refused for a clock behind (`execution_clock_behind` is made no more); every proof of the session is held to 30 seconds from its request, and one whose stated end moved on by less than the time since the proof before it is held to that proof; a clock ahead is named (`execution_clock_ahead`) from an answer that says it was not stored, with the same pause | implemented (Desktop #279) |
| 5, 6. A message whose addressing the server does not know (`addressing_unknown`) is described and offered only for the Agents it is for, as the Desktop reads the decrypted message (`mention`, `mention_or_direct`), on the card and on the notice; a copy cancelled in the send queue, or edited so that it no longer names its message, offers that message again | implemented (Desktop #277); the rows need a server whose status lists them (server #121) |
| 5, 6. The Desktop and the Agent's computer read whom an encrypted message is for by one rule | implemented (Desktop #283) |
| 5, 6. An encrypted message for a paused or stopped Agent reads as a plain one; the device that sent a message again tells the server, so every device of its sender says it was sent again and offers nothing for it | implemented (Desktop #285); needs a server that keeps these (server #122); a server without the record keeps only the new message's name, read by the devices that load it, as before |
| 5, 6. The card on the reader's own message says that its run's outcome, or its reply's delivery, is unknown, in the notice's words, with the review of the original task records or who can review them; a message whose run began and failed is read in its own scope no more | implemented (Desktop #296) |
| 6. A run card that says its run goes on shows the run as gone offline on the Desktop of the message's sender once the message's status says the run is over or its outcome unknown (until Desktop #300); the Agent's later edit that ends the run shows as it says | implemented (Desktop #298); every other reader's card says the run goes on until the Agent's computer is back (Known bounds) |
| 6. The run card of a run that the status of its sender's message says ended shows the end that row implies (failed, or stopped when the card says it is stopping; completed; gone offline for an unknown outcome or delivery), and keeps it in memory until the Agent edits the card, also when no read lists the message any more (for a card drawn while a read said it, until Desktop #303) | implemented (Desktop #300); after a restart the card says the run goes on until a read lists the message again (Known bounds) |
| 6. The end that a read of the status of the sender's message says of its run is kept from that read on, also for a run card that is not on screen; while a card shows such an end, an action of the sender's that has no receipt reads as unconfirmed; the notice reads a run that failed while its card says it is stopping as stopped, as the card does | implemented (Desktop #303) |
| 2, 3. The lease's renewal is made before a turn's start when it is due or falls due within the start's asks (8 seconds), in all five drivers; the asks still end at the latest moment of that renewal, and the line that ends them says what ended them; work that ends before the start is asked is named with the step it ended at | implemented (Desktop #278, #282); the renewed lease leaves the asks 5 to 10 seconds, so 2 to 4 asks, and under a 30-second window a first ask that waits out its 15-second timeout gets no second ask, and its message stays unknown (Known bounds) |
| 3. A message whose intake ended `blocked` has an end the daemon keeps, so it frees its place in the queue; the saved first start of a message blocked for its allowance before that start reached the server is sent again once a budget is applied here, so that the server's refusal for the budget gives its place back | implemented (Desktop #280); the server refuses such a start for the budget before it reads the message's state (pinned by a test in server #121) |
| 5, 6. A message for an Agent that messages saying nothing here push out of a full read of the room is read in its own scope: for an Agent that a row of the room named or that the message mentions by its Agent ID, never for a reply in a thread, and no more once its rows there are final | implemented (Desktop #285, #289); a read lists the messages that no computer may ever read besides its 16 (server #127), and the rows do not tell those apart, so a read counts as full also when they fill it (Known bounds) |
| 5, 6. Only the reader's own messages are read in their own scope, and one whose own scope listed nothing is not read so again until a read of the room or of a thread lists it; the card on the reader's own message says why it is not offered for an Agent, or that a copy would end the same way, in the notice's words and with no button | implemented (Desktop #293) |
| 3. A message that ends `cancelled` ends only itself and stops nothing else, since the server also ends a message so when its room no longer holds the Agent; an owner's Stop made on another computer reaches the Agent's turns through the server, which refuses their next renewal | implemented (Desktop #304) |
| 4. A pooled turn's activity lease is held on the wall clock to its end in this computer's terms, by every step under it and by the store's commit gate, so that a clock behind the server's does not hold it past the server's end after a sleep | implemented (Desktop #299); the wall clock at the lease request's send is reconstructed, so a sleep while that request is under way is not seen (Known bounds) |
