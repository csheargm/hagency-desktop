#!/usr/bin/env python3
"""A pool whose running Agent holds the whole monthly maximum, and the list of who may request.

Reproduces what an owner hit on a published pool (9 M a month, one running Agent holding all
9 M): the per-request floor came from an estimate that missed the Agent, so the page offered
1 M - 9 M; the maximum's lock reason hid the amendment's own; nothing said the month was all
given out; and a username typed with a capital was refused while a misspelt one counted.
"""
import argparse, json, subprocess
from pathlib import Path
from check_full_bundle import APP, fixture
SETUP='''
A.redraw=fn(){} A.save=fn(){return true}
// No device storage here: the per-pool drafts start empty and stay in memory.
let fs={exists:fn(path){return false} read:fn(path){return "{}"} write:fn(path,data){return true}}
H.pool_drafts={account:"@owner:test" quota:[]}
H.ready=true H.busy=false H.command=nil H.calls=[] H.callbacks=[] H.entry_role="owner" H.page="resource_detail"
H.session={account:"@owner:test" device:"device" canAdmitResources:false features:["resource-pool-agents-v1","pool-grant-succession-v1"]}
host.request=fn(service,args,done){H.calls.push({service:service args:args}) H.callbacks.push(done)}
let reply=fn(index,data){H.callbacks[index]({is_ok:true data:data})}
let find=fn(service){let at={i:-1} for index call in H.calls {if call.service==service && at.i<0 {at.i=index}} return at.i}
let now=1793334588000
let pool=fn(id,name,ceiling,remaining,committed,spent,quota){return {id:id model:"model-"+id framework:"codex" reasoning:"medium" published:false capabilities:["coding"] localName:{name:name revision:1} budget:{remainingTokens:remaining reserved:committed pool:{ceiling:ceiling committed:committed period:"monthly"} seat:{quota:quota}} usage:{spent:spent spend_period_key:"2026-10"}}}
let main=pool("resource_main","Research",9000000,0,9000000,350000,50000000)
let spare=pool("resource_spare","Spare",20000000,20000000,0,0,50000000)
let conn={id:"con_main" label:"Research" resourceId:"resource_main" ownerMxid:"@owner:test" coordinatorMxid:"@owner:test" executorDeviceId:"device" state:"admitted"}
let spare_conn={id:"con_spare" label:"Spare" resourceId:"resource_spare" ownerMxid:"@owner:test" coordinatorMxid:"@owner:test" executorDeviceId:"device" state:"admitted"}
let grant={id:"con_main" ownerMxid:"@owner:test" publishedTokens:9000000 grantRevision:1 currentPeriodEndMs:1793491200000}
let detail=fn(row,amend){return {protocol:"hagency-management-v1" resource:row editing:{allowed:false reason:"previously_offered"} choices:[] ceiling:{tokens:row.budget.pool.ceiling period:"monthly"} ceilingAmendment:amend observedAtMs:now}}
let amendment={allowed:true reason:nil sequence:1 minimumTokens:9000000 perRequestTokens:9000000}
let open=fn(row){
    H.resources=[main,spare]
    H.resource_detail=detail(row,amendment)
    H.pool_info={rid:row.id conn:conn connState:"ready" grant:grant grantState:"ready" board:{grantReviewAvailable:true} boardState:"ready" requests:0 alerts:0 tools:0 stopped:0 workspaces:0 agents:1 inuse:1 now:now using:[] floor:nil}
    A.pool_edit_sync()
}
let floor_reply={contributionId:"con_main" heldTokens:9000000 heldAgents:1 perRequestTokens:9000000 mostTokens:9000000 periodEndMs:1793491200000}
'''
# Deleting a pool: its connections, requests and template, as the native lists return them.
DELETE_COMMON='''
let last=fn(service){let at={i:-1} for index call in H.calls {if call.service==service {at.i=index}} return at.i}
let fail=fn(service,code){H.callbacks[last(service)]({is_ok:false error:code})}
let live={id:"con_main" label:"Research" resourceId:"resource_main" ownerMxid:"@owner:test" coordinatorMxid:"@owner:test" executorDeviceId:"device" state:"admitted" revision:4}
let closed={..live state:"revoked" revision:5}
let running={id:"req_run" poolId:"con_main" state:"approved_waiting_executor" revision:3 canStopSupply:true canDecide:false resourceOwnerMxid:"@owner:test" definition:{name:"littlewhite"}}
let asked={id:"req_ask" poolId:"con_main" state:"pending_approval" revision:1 canStopSupply:true canDecide:true resourceOwnerMxid:"@owner:test" definition:{name:"bigwhite"}}
let ended={id:"req_old" poolId:"con_main" state:"revoked" revision:5 canStopSupply:false canDecide:false resourceOwnerMxid:"@owner:test" definition:{name:"old"}}
let tpl={id:"tpl_1" name:"Helper" role:"coding" enabled:true}
// One round of reads: the connections, this pool's requests, its templates.
let round=fn(conns,requests,templates){
    reply(last("hagency.connections.list"),{items:conns nextAfter:nil})
    let at=last("hagency.pools.agents.list")
    assert(H.calls[at].args.poolId=="con_main")
    reply(at,{items:requests nextAfter:nil})
    reply(last("hagency.templates.list"),{resourceId:"resource_main" revision:"tr1" items:templates roles:[]})
}
H.resources=[main,spare]
'''
CASES={
'local_agents_refresh_without_pool_support': '''
H.entry_role="manager" H.page="pool_agents" H.session.features=[] H.session.localAgentsHere=true
A.refresh_page()
assert(find("hagency.personal_agents.list")>=0)
assert(find("hagency.pools.agents.list")==-1)
''',
'local_agent_add_opens_only_on_the_hosting_device': '''
H.entry_role="manager" H.page="pool_agents" H.session.features=[] H.local_list=[]
let opened=[]
A.native_open=fn(destination){opened.push(destination)}
let tap_add=fn(node){
    if !node.is_object(){return}
    for i key child in node {
        if key.to_string()=="local_add"{child.on_click()}
        tap_add(child)
    }
}
for here in [false,true] {
    H.session.localAgentsHere=here
    let page=View{POOL_PAGE_CONTENT}
    tap_add(page)
    if here {assert(opened.len()==1 && opened[0]=="local_agents")} else {assert(opened.len()==0)}
}
''',
'published_parent_is_not_counted_again_when_approving_an_agent': '''
main.budget.pool.ceiling=500000000 main.budget.pool.committed=500000000 main.budget.remainingTokens=0
open(main)
let g={id:"con_main" ownerMxid:"@owner:test" publishedTokens:500000000 perRequestTokens:125000000 grantRevision:1 currentPeriodEndMs:1793491200000}
H.pool_info.grant=g H.pool_info.floor={held:0 agents:0 most:500000000 perRequest:125000000}
H.pool_meta={conns:[conn] grants:[g] requests:[] counts:[] now:now}
let q={poolId:"con_main" requestedTokens:30000000}
assert(A.reqs_blocked(q)=="")
assert(A.reqs_after(q).search("470 M")>=0)
H.pool_raise={rid:"resource_main" drawn:0 tokens:nil name:"Cucumber" asked:30000000}
A.pool_raise_apply()
assert(H.pool_raise==nil)
assert(H.pool_edit.max==H.pool_edit.maxBase)
// The real child ledger still blocks an insufficient pool, and the Agent
// maximum is separate from the pool's total.
H.pool_info.floor.held=490000000
assert(A.reqs_blocked(q).search("10 M")>=0)
q.requestedTokens=126000000
assert(A.reqs_blocked(q).search("125 M")>=0)
// No native reading must stay unknown. The server/native reservation checks
// capacity after consent; 0 parent headroom cannot disable owner approval.
q.requestedTokens=30000000 H.pool_info=nil
assert(A.reqs_blocked(q)=="" && A.reqs_after(q)=="")
g.nativeAvailableTokens=20000000
assert(A.reqs_blocked(q).search("20 M")>=0)
g.nativeAvailableTokens=500000000
assert(A.reqs_blocked(q)=="")
''',
'recurring_terminal_and_renewal_statuses_are_truthful': '''
let row={state:"rejected" reservationState:"pending" blockingReason:nil runtimeState:"idle" currentPeriod:{state:"revoked"}}
assert(A.pool_tone(row)=="attention")
assert(A.pool_period_state(row)==A.t("Request declined","申请已拒绝"))
row.state="expired"
assert(A.pool_tone(row)=="")
assert(A.pool_period_state(row)==A.t("Request expired","申请已过期"))
row.state="open" row.currentPeriod.state="renewal_refused" row.blockingReason="agent_period_renewal_refused"
assert(A.pool_tone(row)=="attention")
assert(A.pool_period_state(row).search(A.t("Renewal refused","续期被拒绝"))>=0)
row.currentPeriod.state="request_limit_exceeded"
assert(A.pool_period_state(row).search(A.t("per-Agent maximum","单个 Agent 上限"))>=0)
for code in ["agent_generation_overflow","agent_period_terms_changed","pool_agent_request_limit_exceeded"] {
    assert(A.pool_reason(code).search(A.t("saved request is retained","已保存的请求"))<0)
}
''',
'completed_resource_retry_replaces_submitting_notice': '''
open(main)
H.resource_id="resource_main"
let args={commandId:"same-request" resourceId:"resource_main" expectedRevision:"old" expectedCeilingSequence:1 ceiling:{kind:"monthly" tokens:500000000}}
for code in ["management_ceiling_below_commitments","management_outcome_unknown","resource_edit_cancelled","provider_confirmation_expired","native_confirmation_expired"] {
    H.calls=[] H.callbacks=[] H.command={service:"hagency.resources.edit" args:args} H.pool_result=nil
    A.retry_command()
    assert(H.busy && H.calls[0].args.commandId=="same-request")
    H.callbacks[0]({is_ok:false error:code})
    assert(!H.busy && H.notice=="" && A.settings_feedback().kind=="pool")
    assert(A.settings_feedback().text.search(A.t("Submitting","正在提交"))<0)
    if code=="management_outcome_unknown" || code=="native_confirmation_expired" {assert(H.command.args.commandId=="same-request")}
    else {assert(H.command==nil)}
    A.settings_feedback_done("pool")
    assert(A.settings_feedback()==nil)
}
''',

'pool_summary_reads_published_defaults_instead_of_original_configuration': '''
open(main)
H.resource_detail.executionPolicy={yolo:false}
H.pool_info=nil
A.pool_info_load("resource_main")
let guard={n:0}
while find("hagency.web_catalog.get")<0 && guard.n<20 {
    let at=H.calls.len()-1
    let service=H.calls[at].service
    reply(at,{items:if service=="hagency.connections.list" {[conn]} else if service=="hagency.pools.list" {[grant]} else {[]} nextAfter:nil observedAtMs:now})
    guard.n=guard.n+1
}
let at=find("hagency.web_catalog.get")
assert(at>=0 && H.calls[at].args.resourceId=="resource_main")
assert(A.pool_default_yolo(H.resource_detail)==nil)
reply(at,{resourceId:"resource_main" revision:"published-2" defaultYolo:true})
assert(A.pool_default_yolo(H.resource_detail)==true)
assert(!A.resource_default_yolo(H.resource_detail))
// A confirmed switch back also updates the summary. Never borrow another pool's policy.
A.pool_default_received("resource_main",{resourceId:"resource_main" revision:"published-3" defaultYolo:false})
assert(A.pool_default_yolo(H.resource_detail)==false)
H.resource_detail.resource.id="different"
assert(A.pool_default_yolo(H.resource_detail)==nil)
H.resource_detail.editing.allowed=true H.resource_detail.executionPolicy.yolo=true
assert(A.pool_default_yolo(H.resource_detail)==true)
''',
'split_total_and_request_limit_are_preserved_on_native_handoff': '''
main.budget.pool.ceiling=20000000
open(main)
H.pool_info.grant={id:"con_main" ownerMxid:"@owner:test" publishedTokens:20000000 perRequestTokens:5000000 grantRevision:1 currentPeriodEndMs:1793491200000}
let v=A.pool_view(H.resource_detail)
assert(v.publishedTokens==5000000 && v.totalTokens==20000000)
main.budget.pool.committed=20000000 main.budget.remainingTokens=0
H.pool_info.floor=A.pool_floor_read({is_ok:true data:{contributionId:"con_main" heldTokens:5000000 heldAgents:0 mostTokens:20000000}},"con_main")
v=A.pool_view(H.resource_detail)
assert(A.pool_available(v)==15000000 && !A.pool_full(v) && v.status.key=="published")
H.pool_meta={conns:[conn] grants:[H.pool_info.grant] requests:[] counts:[] now:now}
let card=A.pool_row(main)
assert(card.status.key=="published" && !card.low && card.capacity.search("20 M")>=0 && card.capacity.search("5 M")>=0)

H.resource_id="resource_main"
A.pool_succeed("amendment",5000000,nil)
let call=H.calls[H.calls.len()-1]
assert(call.args.proposedTokens==20000000 && call.args.proposedPerRequestTokens==5000000)
assert(A.pool_limit({publishedTokens:20000000 perRequestTokens:5000000})==5000000)
assert(A.pool_limit({publishedTokens:20000000 perRequestTokens:5000000 nativeAvailableTokens:3000000})==3000000)
assert(A.pool_limit({publishedTokens:20000000 perRequestTokens:0})==nil)
assert(A.pool_limit({publishedTokens:20000000 perRequestTokens:20000001})==nil)
''',

# Deleting a pool in use: its page says how many Agents use it and lists every step; once
# confirmed, each step runs in turn on what is left, then this computer finishes up and the
# pool is deleted. Nothing changes before the owner confirms.
'pool_delete_lists_what_it_takes_and_does_each_step_in_turn': DELETE_COMMON+'''
let writes=[] fs.write=fn(path,data){writes.push({path:path data:data}) return true}
A.pool_sub_open("pool_delete","resource_main")
assert(H.page=="pool_delete" && H.pool_del.phase=="loading" && H.pool_del.name=="Research")
assert(A.pool_sub_title()==A.t("Delete Pool","删除资源池") && A.nav_entry().key=="pool_delete/resource_main")
round([live,spare_conn],[running,asked,ended],[tpl])
let d=H.pool_del
assert(d.phase=="ready" && d.total.using==1 && d.total.waiting==1 && d.total.templates==1 && d.total.server)
let steps=A.pool_del_steps(d)
assert(steps.len()==6 && steps[0].key=="agents" && steps[1].key=="requests" && steps[2].key=="templates" && steps[3].key=="server" && steps[4].key=="finish" && steps[5].key=="delete")
assert(steps[0].title==A.t("Stop 1 Agent","停止 1 个 Agent") && steps[0].text.search("littlewhite")>=0 && steps[0].state=="todo")
assert(A.pool_del_title(d)==A.t("Delete “Research”?","删除「Research」？"))
assert(A.pool_del_summary(d)==A.t("1 Agent is using this pool. 1 request is waiting for your decision.","有 1 个 Agent 正在使用这个资源池。1 个申请在等你审批。"))
assert(last("hagency.intent.new")<0 && writes.len()==0 && !A.pool_dels_has("resource_main"))
A.pool_del_go()
assert(d.phase=="running" && A.pool_dels_has("resource_main") && writes.len()==1 && writes[0].path=="pool-deletes-v1.json")
assert(A.pool_row(main).status.key=="deleting")
round([live],[running,asked],[tpl])
assert(d.step=="agents")
reply(last("hagency.intent.new"),{commandId:"cmd_1"})
let stop=H.calls[last("hagency.pools.agents.stop")]
assert(stop.args.requestId=="req_run" && stop.args.expectedRevision==3 && stop.args.commandId=="cmd_1")
reply(last("hagency.pools.agents.stop"),{request:running})
assert(H.calls[last("hagency.intent.acknowledge")].args.commandId=="cmd_1")
round([live],[asked],[tpl])
assert(d.step=="requests" && A.pool_del_steps(d)[0].state=="done" && A.pool_del_steps(d)[1].state=="active")
reply(last("hagency.intent.new"),{commandId:"cmd_2"})
let decline=H.calls[last("hagency.pools.agents.decide")]
assert(decline.args.requestId=="req_ask" && decline.args.approve==false && decline.args.commandId=="cmd_2")
reply(last("hagency.pools.agents.decide"),{request:asked})
round([live],[],[tpl])
assert(d.step=="templates")
let drop=H.calls[last("hagency.templates.delete")]
assert(drop.args.id=="tpl_1" && drop.args.expectedRevision=="tr1" && drop.args.resourceId=="resource_main")
reply(last("hagency.templates.delete"),{commandId:"tcmd" resourceId:"resource_main" definitionId:"tpl_1" expectedRevision:"tr1" operation:"template_delete" change:{operation:"delete"}})
reply(last("hagency.templates.command.apply"),{commandId:"tcmd" resourceId:"resource_main" definitionId:"tpl_1"})
assert(H.calls[last("hagency.intent.acknowledge")].args.commandId=="tcmd")
round([live],[],[])
assert(d.step=="server")
reply(last("hagency.intent.new"),{commandId:"cmd_3"})
let revoke=H.calls[last("hagency.connections.revoke")]
assert(revoke.args.contributionId=="con_main" && revoke.args.expectedRevision==4 && revoke.args.commandId=="cmd_3")
reply(last("hagency.connections.revoke"),{admission:{}})
// Disconnected: until this computer has finished up, the page says what it waits for.
round([closed],[],[])
assert(d.step=="finish")
let t0=timers.len()
reply(last("hagency.web_catalog.get"),{resourceId:"resource_main" revision:"r9" canRetire:false retireBlockedReason:"active_grant"})
assert(d.phase=="waiting" && A.pool_del_summary(d)==A.pool_del_wait_text("active_grant") && A.pool_del_steps(d)[4].state=="wait")
assert(timers.len()==t0+1)
timers[timers.len()-1]()
assert(d.phase=="running")
round([closed],[],[])
reply(last("hagency.web_catalog.get"),{resourceId:"resource_main" revision:"r10" canRetire:true retireBlockedReason:nil})
assert(d.step=="delete")
let prepare=H.calls[last("hagency.web_catalog.prepare")]
assert(prepare.args.resourceId=="resource_main" && prepare.args.expectedRevision=="r10" && prepare.args.change.operation=="retire")
reply(last("hagency.web_catalog.prepare"),{commandId:"wcmd" resourceId:"resource_main" expectedRevision:"r10" change:{operation:"retire"}})
reply(last("hagency.web_catalog.command.apply"),{commandId:"wcmd" resourceId:"resource_main" operation:"retire" retired:true})
assert(H.calls[last("hagency.intent.acknowledge")].args.commandId=="wcmd")
// Deleted: off this device's list, and the pool list says so.
assert(d.phase=="done" && !A.pool_dels_has("resource_main") && A.pool_del_run("resource_main")==nil && writes.len()==2)
assert(H.page=="resources" && H.pool_list_result.text==A.t("Deleted “Research”. Its usage history is kept.","已删除「Research」，用量历史已保留。"))
''',
# A pool nothing uses, on no server: deleting it is the one step, and it is always offered.
'pool_delete_of_an_unused_pool_only_deletes_it': DELETE_COMMON+'''
A.pool_sub_open("pool_delete","resource_spare")
reply(last("hagency.connections.list"),{items:[live] nextAfter:nil})
assert(last("hagency.pools.agents.list")<0)
reply(last("hagency.templates.list"),{resourceId:"resource_spare" revision:"t0" items:[] roles:[]})
let d=H.pool_del
let steps=A.pool_del_steps(d)
// Every action is listed; the ones this pool doesn't need say so.
assert(d.phase=="ready" && steps.len()==6 && steps[5].key=="delete" && steps[5].state=="todo")
assert(steps[0].state=="skip" && steps[1].state=="skip" && steps[2].state=="skip" && steps[3].state=="skip" && steps[4].state=="skip")
assert(steps[0].text==A.t("No Agent is using it.","没有 Agent 在使用它。") && steps[3].text==A.t("It isn’t connected.","它没有连接服务器。") && A.pool_del_state_text("skip")==A.t("Not needed","无需处理"))
assert(A.pool_del_summary(d)==A.t("No Agent is using this pool. It isn’t connected to the server.","没有 Agent 在使用这个资源池。它也没有连接服务器。"))
assert(A.pool_adv_delete_note("resource_spare")==A.t("You’ll first see what deleting it takes: its Agents, requests and server connection. Nothing changes until you confirm.","会先列出删除要做的事：它的 Agent、申请和服务器连接。确认后才会执行。"))
A.pool_del_go()
reply(last("hagency.connections.list"),{items:[] nextAfter:nil})
reply(last("hagency.templates.list"),{resourceId:"resource_spare" revision:"t0" items:[] roles:[]})
assert(last("hagency.intent.new")<0 && A.pool_del_steps(d)[5].state=="active" && A.pool_del_steps(d)[4].state=="skip")
reply(last("hagency.web_catalog.get"),{resourceId:"resource_spare" revision:"s1" canRetire:true})
reply(last("hagency.web_catalog.prepare"),{commandId:"w1" resourceId:"resource_spare" expectedRevision:"s1" change:{operation:"retire"}})
reply(last("hagency.web_catalog.command.apply"),{commandId:"w1" resourceId:"resource_spare" operation:"retire" retired:true})
assert(d.phase=="done" && H.page=="resources")
''',
# A deletion kept from before goes on by itself. A request that closed meanwhile is passed
# over after one fresh try; a step refused for any other reason stops there and says why,
# and Try Again starts over.
'a_kept_deletion_goes_on_and_stops_on_a_refused_step': DELETE_COMMON+'''
H.pool_dels={account:"@owner:test" rows:[{rid:"resource_main" name:"Research" total:{using:1 waiting:0 templates:0 server:true names:"littlewhite"}}]}
H.pool_meta={conns:[] grants:[] requests:[] counts:[] now:now}
assert(A.pool_row(main).status.key=="deleting" && A.pool_adv_delete_note("resource_main")==A.t("Deleting is under way. It finishes by itself, even after a restart.","正在删除，会自动完成，重启后也会继续。"))
A.pool_dels_resume()
let d=A.pool_del_run("resource_main")
assert(d!=nil && d.phase=="running" && A.pool_del_steps(d).len()==6 && A.pool_del_steps(d)[0].title==A.t("Stop 1 Agent","停止 1 个 Agent") && A.pool_del_steps(d)[1].state=="skip")
round([live],[running],[])
reply(last("hagency.intent.new"),{commandId:"c1"})
fail("hagency.pools.agents.stop","pool_agent_request_closed")
round([live],[running],[])
reply(last("hagency.intent.new"),{commandId:"c2"})
fail("hagency.pools.agents.stop","pool_agent_request_closed")
round([live],[running],[])
assert(d.step=="server" && d.phase=="running")
reply(last("hagency.intent.new"),{commandId:"c3"})
fail("hagency.connections.revoke","management_permission_required")
round([live],[running],[])
reply(last("hagency.intent.new"),{commandId:"c4"})
fail("hagency.connections.revoke","management_permission_required")
assert(d.phase=="failed" && d.error==A.error_text("management_permission_required") && A.pool_del_title(d)==A.t("Not Deleted Yet","还没有删除"))
let server={state:""} for s in A.pool_del_steps(d) {if s.key=="server" {server.state=s.state}}
assert(server.state=="failed" && A.pool_del_steps(d)[0].state=="done" && A.pool_dels_has("resource_main"))
// The pool list and Advanced Settings say it stopped, not that it is still going.
assert(A.pool_row(main).status.text==A.t("Deletion stopped","删除已停止") && A.pool_row(main).status.tone=="attention")
assert(A.pool_adv_delete_note("resource_main")==A.t("Deleting stopped at a step it couldn’t finish. Open it to see why and try again.","删除在某一步没能完成。打开可查看原因并重试。"))
// Opening its page shows where it stopped; Try Again starts over.
H.page="pool_advanced" A.pool_sub_open("pool_delete","resource_main")
assert(H.pool_del==d && d.phase=="failed")
A.pool_del_go()
assert(d.phase=="running" && d.skip.len()==0)
// Stop Deleting: only once it has stopped or waits. The pool stays as it is, off the list of
// deletions, and its row no longer says it is being deleted.
A.pool_del_cancel() assert(A.pool_del_run("resource_main")==d)
fail("hagency.connections.list","management_unavailable")
assert(d.phase=="failed" && A.pool_del_note(d)==A.t("If you stop deleting, the pool stays as it is now. Steps already done stay done.","如果停止删除，资源池会保持现在的样子，已完成的步骤不会撤回。"))
A.pool_del_cancel()
assert(H.pool_del==nil && A.pool_del_run("resource_main")==nil && !A.pool_dels_has("resource_main") && A.pool_row(main).status.key!="deleting")
''',
# Deletions kept on this device are read back once, for this account only; a malformed entry
# or file gives nothing rather than a wrong step list.
'kept_deletions_are_read_back_for_this_account_only': '''
let stored={version:1 account:"@owner:test" rows:[{rid:"resource_main" name:"Research" total:{using:2 waiting:0 templates:1 server:true names:"a, b"}},{rid:"resource_spare" name:7 total:{using:"x"}},{rid:9 name:"bad"}]}
fs.exists=fn(path){return path=="pool-deletes-v1.json"} fs.read=fn(path){return stored.to_json()}
A.pool_dels_load()
let rows=H.pool_dels.rows
assert(rows.len()==2 && rows[0].total.using==2 && rows[0].total.templates==1 && rows[0].total.server==true && rows[0].total.names=="a, b")
assert(rows[1].rid=="resource_spare" && rows[1].name=="" && rows[1].total==nil)
let d=A.pool_del_kept("resource_main","Research")
assert(d.planned && A.pool_del_steps(d)[0].title==A.t("Stop 2 Agents","停止 2 个 Agent") && A.pool_del_steps(d)[1].state=="skip" && A.pool_del_steps(d)[2].state=="todo")
assert(!A.pool_del_kept("resource_spare","Spare").planned)
stored.account="@other:test" A.pool_dels_load() assert(H.pool_dels.rows.len()==0)
fs.read=fn(path){return "not json"} A.pool_dels_load() assert(H.pool_dels.rows.len()==0)
''',
'aggregate_pool_hold_does_not_raise_per_agent_minimum': '''
open(main)
let v=A.pool_view(H.resource_detail)
assert(v.quotaMode=="amend" && v.publishedTokens==9000000)
// The running Agent isn't among the requests the page counts: the estimate knows no floor,
// which is how the page offered 1 M - 9 M.
assert(A.pool_quota_floor(v)==nil && A.pool_quota_min(v)==1 && A.pool_quota_fixed(v)==nil)
// The window's own record says what running Agents hold.
H.pool_info.floor=A.pool_floor_read({is_ok:true data:floor_reply},"con_main")
assert(A.pool_quota_floor(v)==nil && A.pool_quota_min(v)==1)
assert(H.pool_info.floor.held==9000000 && H.pool_info.floor.agents==1)
// A reply for another pool, or a refusal, is no floor.
assert(A.pool_floor_read({is_ok:true data:{contributionId:"con_other" heldTokens:1}},"con_main")==nil)
assert(A.pool_floor_read({is_ok:false error:"management_grant_succession_required"},"con_main")==nil)
''',
'the_page_reads_the_floor_of_a_published_month': '''
H.resources=[main] H.resource_detail=detail(main,amendment) H.pool_info=nil
A.pool_info_load("resource_main")
assert(H.calls[0].service=="hagency.connections.list")
reply(0,{items:[conn] nextAfter:nil observedAtMs:now})
assert(H.calls[1].service=="hagency.pools.list")
reply(1,{items:[grant] nextAfter:nil observedAtMs:now})
let guard={n:0}
while find("hagency.grants.floor")<0 && guard.n<8 {reply(H.calls.len()-1,{items:[] nextAfter:nil}) guard.n=guard.n+1}
let at=find("hagency.grants.floor")
assert(at>=0 && H.calls[at].args.contributionId=="con_main")
reply(at,floor_reply)
assert(H.pool_info.floor.held==9000000 && H.pool_info.floor.most==9000000 && H.pool_info.floor.agents==1)
''',
'per_agent_limit_can_be_lowered_even_when_total_is_all_reserved': '''
open(main)
H.pool_info.floor=A.pool_floor_read({is_ok:true data:floor_reply},"con_main")
let v=A.pool_view(H.resource_detail)
assert(A.pool_quota_fixed(v)==nil && A.pool_quota_min(v)==1)
// The resource total still cannot be lowered below aggregate commitments.
assert(v.maxMin==9000000)
H.pool_info.floor=A.pool_floor_read({is_ok:true data:{contributionId:"con_main" heldTokens:9000000 heldAgents:1 mostTokens:20000000}},"con_main")
assert(A.pool_quota_fixed(v)==nil && A.pool_quota_min(v)==1)
''',
'raising_only_the_total_shows_the_published_change_not_a_per_agent_one': '''
// The maximum went up to 9 M after 5 M was published; each request stays at 2 M.
let raised={..grant publishedTokens:5000000 perRequestTokens:2000000}
open(main)
H.pool_info.grant=raised
A.pool_edit_sync()
let v=A.pool_view(H.resource_detail)
assert(v.quotaMode=="amend" && v.totalTokens==5000000 && v.publishedTokens==2000000 && v.b.ceiling==9000000)
assert(A.pool_whole(H.pool_edit.quota)==2000000)
let s=A.pool_save_state()
assert(s.publicationDirty && !s.maxDirty && s.quotaDirty)
assert(s.label==A.t("Update Pool Allowance","更新资源池额度"))
assert(s.note==A.t("Published pool allowance · ","已发布的资源池额度 · ")+A.tokens(5000000)+" → "+A.tokens(9000000))
// The per-Agent value did not change, so it is not marked unsaved (it said 2 M → 2 M).
assert(A.pool_unsaved().quota=="")
// A real per-Agent change is still marked.
H.pool_edit.quota="3000000"
assert(A.pool_unsaved().quota==A.t("Unsaved · ","未保存 · ")+A.tokens(2000000)+" → "+A.tokens(3000000))
''',
'a_month_all_given_out_says_so_and_how_to_give_more': '''
open(main)
H.pool_meta={epoch:0 conns:[conn,spare_conn] connsError:false grants:[grant,{id:"con_spare" ownerMxid:"@owner:test" publishedTokens:nil grantRevision:nil}] grantsError:false requests:[] counts:[] now:now board:nil boardState:"ready"}
H.pool_info.floor=A.pool_floor_read({is_ok:true data:floor_reply},"con_main")
let v=A.pool_view(H.resource_detail)
assert(A.pool_full(v) && v.status.key=="full")
assert(A.pool_full_title(v)==A.t("October’s 9 M is all given out","10 月的 9 M 已全部分出"))
assert(A.pool_full_why(v).search("9 M")>=0)
// Ways forward: a higher maximum here, or Spare, admitted and not published this month.
assert(A.pool_can_raise(v) && A.pool_full_no_raise(v)=="")
let others=A.pool_full_others(v)
assert(others.len()==1 && others[0].rid=="resource_spare" && others[0].kind=="publish")
assert(A.pool_full_other_label(others[0])==A.t("Publish ","发布 ")+"Spare")
// Raising preselects room for one more request at this month's limit.
H.pool_raise={rid:"resource_main" drawn:0 tokens:nil name:nil asked:9000000 why:"full"}
A.pool_raise_apply()
assert(H.pool_raise.drawn==18000000 && A.pool_whole(H.pool_edit.max)>=18000000 && A.pool_raising("resource_main"))
assert(A.pool_raise_line("resource_main").search("18 M")>=0)
// At the account limit the maximum can't go up, and the card says so instead of offering it.
let capped=pool("resource_main","Research",9000000,0,9000000,350000,9000000)
open(capped)
H.pool_info.floor=A.pool_floor_read({is_ok:true data:floor_reply},"con_main")
let w=A.pool_view(H.resource_detail)
assert(!A.pool_can_raise(w) && A.pool_full_no_raise(w).search("9 M")>=0)
''',
'the_maximums_lock_reason_is_the_amendments_own': '''
// Given-out capacity never locks the maximum: an offered pool amends it. The amendment's reason wins.
let refused={allowed:false reason:"monthly_ceiling_required" sequence:0 minimumTokens:nil perRequestTokens:nil}
assert(A.pool_max_reason("retained_commitments",refused)==A.pool_max_reason(nil,refused))
assert(A.pool_max_reason("retained_commitments",refused).search(A.t("without a monthly maximum","没有设每月上限"))>=0)
// Without the amendment (an older Hagency) the update is the way forward.
assert(A.pool_max_reason("retained_commitments",nil)==A.pool_lock_rule())
// An allowed amendment of a pool with given-out capacity can go up.
open(main)
let v=A.pool_view(H.resource_detail)
assert(v.maxMode=="amend" && v.maxMin==9000000 && v.maxMax==50000000)
''',
'typed_names_are_lower_case_and_count_once_they_exist': '''
open(main)
H.who.rid="resource_main" H.who.picks=[]
// "LiSi" was refused for its capitals; it means @lisi.
assert(A.who_mxid("LiSi")=="@lisi:test" && A.who_mxid("@ZHAOLIU:test")=="@zhaoliu:test")
assert(A.who_mxid("li si")==nil && A.who_mxid("@lisi:elsewhere.test")==nil)
// A typed name counts only once the server says it exists: the misspelt "zhaolu" never did.
H.who.name="zhaolu"
A.who_search(H.who.name)
assert(A.who_typed()==nil && A.who_count()==0)
timers[timers.len()-1]()
let at=find("hagency.people.search")
assert(at>=0 && H.calls[at].args.query=="zhaolu")
reply(at,{server:"test" query:"zhaolu" people:[] exact:{userId:"@zhaolu:test" exists:false}})
assert(A.who_typed()==nil && A.who_count()==0 && A.who_name_bad()!="")
H.who.name="LiSi"
A.who_search(H.who.name)
timers[timers.len()-1]()
let at2=H.calls.len()-1
assert(H.calls[at2].service=="hagency.people.search" && H.calls[at2].args.query=="lisi")
reply(at2,{server:"test" query:"lisi" people:[{userId:"@lisi:test" displayName:"Li Si"}] exact:{userId:"@lisi:test" exists:true}})
assert(A.who_typed()=="@lisi:test" && A.who_count()==1 && A.who_name_bad()=="")
let hits=A.who_hits()
assert(hits.len()==1 && hits[0].id=="@lisi:test" && hits[0].name=="Li Si")
// A later keystroke drops an earlier answer.
H.who.name="li" A.who_search(H.who.name)
let late=H.calls.len()-1
assert(A.who_typed()==nil)
''',
'the_starting_list_is_the_people_the_owner_chats_with': '''
open(main)
H.who.rid="resource_main" H.who.picks=[] H.who.name=""
H.who_list={rid:"resource_main" cid:"con_main" state:"ready" data:{contributionId:"con_main" state:"published" applicants:["@wangwu:test"] changePending:false} code:""}
H.who_people.rid="" H.who_people.knownState="idle"
A.who_people_load("resource_main")
let at=find("hagency.people.search")
assert(at>=0 && H.calls[at].args.query=="")
reply(at,{server:"test" query:"" people:[{userId:"@lisi:test" displayName:"Li Si"},{userId:"@wangwu:test" displayName:"Wang Wu"},{userId:"@zhaoliu:test" displayName:"Zhao Liu"}] exact:nil})
let v=A.pool_view(H.resource_detail)
let people=A.who_candidates(v)
// Everyone the owner chats with on this server, except who is already on this month's list.
assert(people.len()==2 && people[0]=="@lisi:test" && people[1]=="@zhaoliu:test")
assert(A.who_display("@zhaoliu:test")=="Zhao Liu" && A.who_source(v,"@zhaoliu:test")==A.t("In a chat with you","和你在同一个聊天里"))
''',
# The owner closed a pool's server connection; the last grant the pool list knows still names
# what was published. A closed connection publishes nothing, on every page that says so.
'a_closed_connection_is_not_published': '''
open(main)
H.connection_capacity={id:"con_main" epoch:1 state:"ready" pool:grant}
assert(A.connection_capacity_active(conn))
assert(A.sub_connection_status(conn)==A.t("Published · ready for Agents","已发布，可以使用"))
let closed={id:"con_main" label:"Research" resourceId:"resource_main" ownerMxid:"@owner:test" coordinatorMxid:"@owner:test" executorDeviceId:"device" state:"revoked"}
assert(!A.connection_capacity_active(closed))
assert(A.sub_connection_status(closed)!=A.t("Published · ready for Agents","已发布，可以使用"))
assert(A.server_status(closed).text==A.t("Connection closed","连接已关闭"))
assert(!A.pool_published(closed,grant))
''',
'pool_meta_load_deduplicates_shared_approvals_and_coalesces_redraws': '''
H.page="resources" H.entry_role="owner" H.busy=false H.command=nil H.calls=[]
let p1=pool("resource_1","Alpha",10000000,0,10000000,0,10000000)
let p2=pool("resource_2","Beta",10000000,0,10000000,0,10000000)
let p3=pool("resource_3","Gamma",10000000,0,10000000,0,10000000)
H.resources=[p1,p2,p3] H.pool_meta=nil
let redraws={n:0}
A.redraw=fn(){H.redraw_seq=H.redraw_seq+1 redraws.n=redraws.n+1}
A.pool_meta_load()
// Initial wave fans out concurrently without blocking on a single job at a time.
assert(H.calls.len()>=4)
let answered={}
let reply_all=fn(){
    let more=true
    while more {
        more=false
        for i c in H.calls {
            if answered[""+i]!=true {
                answered[""+i]=true more=true
                let s=c.service
                if s=="hagency.onboarding.status" {reply(i,{grantReviewAvailable:true})}
                else if s=="hagency.shared_approvals.list" {reply(i,{approvals:[]})}
                else if s=="hagency.tool_approvals.list" {reply(i,{resourceId:c.args.resourceId approvals:[] observedAtMs:now})}
                else if s=="hagency.alerts.list" {reply(i,{resourceId:c.args.resourceId alerts:[]})}
                else if s=="hagency.stopped.list" {reply(i,{resourceId:c.args.resourceId dispatches:[]})}
                else if s=="hagency.workspaces.list" {reply(i,{resourceId:c.args.resourceId workspaces:[]})}
                else {reply(i,{items:[] nextAfter:nil observedAtMs:now})}
            }
        }
    }
}
reply_all()
let shared_calls={n:0}
for c in H.calls {if c.service=="hagency.shared_approvals.list" {shared_calls.n=shared_calls.n+1}}
assert(shared_calls.n==1)
assert(H.pool_meta.counts.len()==3)
// Shared approvals + pools 1 and 2 stay quiet; only the final count batch redraws (+ 4 top-level reads = 5 total).
assert(redraws.n==5)
// Navigating to a page whose refresh starts A.request redraws once, not twice.
let before=redraws.n
A.navigate("resources")
assert(redraws.n==before+1)
''',
}
def main():
 p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
 source=(APP/'bundle/main.splash').read_text();results=[]
 # Evaluate the shipped page in a View so its named tap targets are available in the VM.
 start=source.index('    if H.ready && (H.page=="pools" || H.page=="pool_apply"')
 pool_pages=source[start:source.index('    if H.needs_signin',start)]
 for lang in ('en','zh-CN'):
  for name,case in CASES.items():
   path=a.output/(lang+'-'+name+'.splash');path.write_text(fixture(source+SETUP+case.replace('POOL_PAGE_CONTENT',pool_pages),lang))
   r=subprocess.run([str(a.vm.resolve()),'root',str(path)],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
   path.with_suffix('.log').write_text(r.stdout);results.append(dict(case=name,language=lang,passed=r.returncode==0))
 (a.output/'report.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(dict(passed=sum(r['passed'] for r in results),total=len(results))));raise SystemExit(not all(r['passed'] for r in results))
if __name__=='__main__':main()
