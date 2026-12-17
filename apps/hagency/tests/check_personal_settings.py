#!/usr/bin/env python3
"""Pinned VM tests of shipped local-Agent settings and original-command callbacks.

Evaluates the whole shipped bundle in EN/CN. The local-Agent list and detail
pages, the page bar (Next/Save/Sync/Cancel) and the alert layer are drawn from
the bundle's own source with inert widget objects; host replies are fixtures.
This is source qualification, not native pixels or execution-device policy
acceptance. The full shipped-root check is separate.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture

def page(source,anchor):
    start=source.index(anchor)
    return source[start:source.index('\n        if H.page',start+1)]

def render_body(source,anchor,end):
    start=source.index(anchor)+len(anchor)
    return source[start:source.index(end,start)]

SETUP='''
let H=mod.hagency let A=mod.personal_settings_actions
let calls=[] let replies=[]
host.request=fn(service,args,done){calls.push({service:service args:args}) replies.push(done)}
A.redraw=fn(){return nil}
A.save=fn(){return true}
H.ready=true H.needs_signin=false H.busy=false H.reading=false H.command=nil H.notice="" H.entry_role=""
H.session={account:"@owner:test" device:"device_a" features:[]}
H.personal_config={choices:nil draft:nil offset:0 epoch:0 result:nil}
H.personal_list=nil H.personal_after=nil H.personal_page=1 H.personal_detail=nil H.personal_id="agent_a" H.personal_mode="detail" H.personal_draft=nil H.personal_result=nil H.personal_observed=nil H.page="personal_agent"
H.local_status=nil H.local_error="" H.local_pending="" H.local_confirm="" H.local_discard="" H.local_after="" H.local_failure="" H.local_kept=nil H.local_rechecked=false
let row={id:"agent_a" displayName:"Personal A" state:"suspended" generation:3 executionDeviceId:"device_a"}
let observation={policyRevision:4 budget:{kind:"tokens" tokens:1000 period:"utc_month"} requests:"ask_owner" highRiskTools:"rules" toolRuleCount:2 directoryRuleCount:1 knownConsumedTokens:17 heldTokens:50 model:{model:"codex-model" reasoningEffort:"high" webSearch:false workspaceConfigured:true}}
let detail={protocol:"hagency-personal-settings-v1" agent:row settings:{supported:true online:true cached:true observedAtUtc:"2026-10-16 00:00:00 UTC" observedAtLocal:"2026-10-16 08:00" observation:observation}}
let listing={protocol:"hagency-personal-settings-v1" items:[row] nextAfter:nil}
let saved={protocol:"hagency-personal-settings-v1" agentId:"agent_a" commandId:"original" policyRevision:5 saved:true}
let answer=fn(index,data){replies[index]({is_ok:true data:data})}
let refuse=fn(index,code){replies[index]({is_ok:false error:code})}
let index_of=fn(service){let at=-1 for i c in calls {if at<0 && c.service==service {at=i}} return at}
let count=fn(service){let n=0 for c in calls {if c.service==service {n=n+1}} return n}
// Writes and their acknowledgements; the detail page's own reads are not writes.
let writes=fn(){let n=0 for c in calls {if c.service!="hagency.personal_agents.get" && c.service!="hagency.personal_agents.status" && c.service!="hagency.personal_agents.model.choices" && c.service!="hagency.personal_agents.list" {n=n+1}} return n}
let Ellipsis=0
let texts=[]
let collect=fn(value){
    if !value.is_object(){return}
    let {text=""}=value
    if text != "" {texts.push(text)}
    for i key child in value {collect(child)}
}
let has=fn(text){for value in texts {if value == text {return true}} return false}
let find=fn(value,id){
    if !value.is_object(){return nil}
    for i key child in value {
        if key.to_string() == id {return child}
        let found=find(child,id)
        if found != nil {return found}
    }
    return nil
}
// Pages are returned from a function: the review VM drops a `let` whose object body
// holds a multi-name destructuring `let`.
let pages_view=fn(){return View{@@PAGES@@}}
let bar_view=fn(){return View{@@BAR@@}}
let alert_view=fn(){return View{@@ALERT@@}}
let root=nil
let draw=fn(){texts.clear() let out={page:pages_view() bar:bar_view() alert:alert_view()} collect(out) root=out return out}
let button=fn(id){return find(root,id)}
let feedback=fn(){let f=A.settings_feedback() if f==nil {return ""} return f.text}
'''
CASES={
  'empty':('H.page="personal_agents" H.personal_list=listing listing.items=[]','assert(has(A.t("No local agents yet","还没有本地 Agent")))'),
  'list':('H.page="personal_agents" H.personal_list=listing','''assert(has("Personal A") && has(A.personal_state("suspended")))
button("personal_open").on_click()
// A row opens the native Agent panel; the page stays.
let open=index_of("hagency.navigation.open")
assert(open>=0 && calls[open].args.destination=="local_agent" && calls[open].args.agentId=="agent_a")
assert(H.page=="personal_agents" && index_of("hagency.personal_agents.get")<0)
answer(open,{})
// The bundle's own detail page (from Advanced settings) still reads the Agent.
A.open_personal_agent_page("agent_a")
let get=index_of("hagency.personal_agents.get")
assert(get>=0 && calls[get].args.id=="agent_a" && H.page=="personal_agent" && H.personal_id=="agent_a")
assert(calls[index_of("hagency.personal_agents.status")].args.id=="agent_a")'''),
  'paging':('H.page="personal_agents" H.personal_list=listing listing.nextAfter="agent_a"','''button("personal_next").on_click()
assert(H.personal_list==nil && H.personal_page==2 && calls[0].service=="hagency.personal_agents.list" && calls[0].args.after=="agent_a" && calls[0].args.limit==16)'''),
  'unsupported':('H.personal_detail=detail detail.settings.supported=false detail.settings.observation=nil','''assert(button("personal_edit")==nil)
assert(has(A.personal_reason("configuration_unsupported")))
A.edit_personal_policy()
assert(H.personal_draft==nil && calls.len()==0)'''),
  'no_observation':('H.personal_detail=detail detail.settings.observation=nil','''assert(button("personal_edit")==nil)
assert(has(A.t("The device hasn’t reported its settings yet. Sync below.","设备尚未上报设置，请在下方同步。")))
assert(!has(A.t("Used","已用")))'''),
  'offline_cache':('H.personal_detail=detail detail.settings.online=false','''assert(has(A.local_tokens(17)+" / "+A.local_tokens(1000)+A.t(" tokens"," token")))
assert(has(A.t("The device is offline. These settings were synced ","设备离线，显示的是 ")+"2026-10-16 08:00"+A.t("; change them once it’s back online.", " 同步的设置，上线后才能更改。")))
assert(!button("personal_edit").enabled && !button("personal_model_edit").enabled)
A.edit_personal_policy()
assert(H.personal_draft==nil && H.personal_mode=="detail" && calls.len()==0)'''),
  'model_safe':('H.personal_detail=detail','''assert(has("codex-model"))
assert(has(A.t("Custom folder","自定义目录")))
assert(has(A.local_mode("rules")) && has("2 / 1"))'''),
  'rules_unchanged':('H.personal_detail=detail','''button("personal_edit").on_click()
assert(H.personal_mode=="edit" && H.personal_draft.highRiskTools=="rules" && H.personal_draft.replacesRules)
assert(!A.personal_valid())
draw() assert(!button("personal_review").enabled)
A.review_personal_policy()
assert(H.personal_mode=="edit" && calls.len()==0 && observation.highRiskTools=="rules")'''),
  'edit_cancel':('H.personal_detail=detail A.edit_personal_policy()','''assert(button("personal_tokens")!=nil && button("personal_review")!=nil && button("personal_submit")==nil)
button("personal_edit_cancel").on_click()
assert(H.personal_mode=="detail" && H.personal_draft==nil && calls.len()==0 && observation.highRiskTools=="rules")'''),
  'review_replacement':('H.personal_detail=detail A.edit_personal_policy() H.personal_draft.highRiskTools="deny" H.personal_draft.tokens="250" A.review_personal_policy()','''assert(H.personal_mode=="review")
assert(has(A.t("This also replaces the current custom tool and folder rules. If the settings on the execution device change meanwhile, this save won’t apply.","这也会替换当前的自定义工具与目录规则。如果执行设备上的设置在此期间被修改，本次保存不会生效。")))
assert(button("personal_submit")!=nil && button("personal_submit").enabled && calls.len()==0)
button("personal_submit").on_click()
assert(calls.len()==1 && calls[0].service=="hagency.intent.new")
answer(0,{commandId:"original"})
let call=calls[1]
assert(call.service=="hagency.personal_agents.policy.save" && call.args.commandId=="original" && call.args.agentId=="agent_a" && call.args.expectedGeneration==3 && call.args.expectedRevision==4)
assert(call.args.policy.budget.tokens==250 && call.args.policy.budget.period=="utc_month" && call.args.policy.highRiskTools=="deny")
assert(H.command.args.commandId=="original")'''),
  # Back from review returns to the edit; leaving changed limits asks before discarding.
  'review_cancel':('H.personal_detail=detail A.edit_personal_policy() H.personal_draft.highRiskTools="ask_owner" A.review_personal_policy()','''assert(H.personal_mode=="review")
button("personal_review_back").on_click()
assert(H.personal_mode=="edit" && H.personal_draft.highRiskTools=="ask_owner")
draw()
button("personal_edit_cancel").on_click()
assert(H.local_discard=="policy" && H.personal_mode=="edit" && calls.len()==0)
draw()
button("local_discard_confirm").on_click()
assert(calls.len()==0 && H.personal_mode=="detail" && H.personal_draft==nil && observation.highRiskTools=="rules")'''),
  'changed_generation':('H.personal_detail=detail A.edit_personal_policy() H.personal_draft.highRiskTools="deny" A.review_personal_policy() row.generation=4','''A.submit_personal_policy()
assert(calls.len()==0)'''),
  'pending_original':('H.personal_detail=detail H.command={service:"hagency.personal_agents.policy.save" args:{commandId:"original"}}','''assert(!button("personal_edit").enabled)
A.edit_personal_policy()
assert(H.personal_draft==nil && H.command.args.commandId=="original" && calls.len()==0)'''),
  'budget_validation':('H.personal_detail=detail A.edit_personal_policy() H.personal_draft.highRiskTools="deny"','''for value in ["","bad","-1","0.5","9007199254740992"] {H.personal_draft.tokens=value assert(!A.personal_valid())}
H.personal_draft.tokens="0" assert(A.personal_valid())
H.personal_draft.tokens="9007199254740991" assert(A.personal_valid())'''),
  # Refresh keeps the settings on screen while it reads them again (#ba5888d5).
  'refresh':('H.personal_detail=detail H.personal_draft={agentId:"agent_a"}','''// Refresh reads the saved requests first, then this Agent again.
let reload=fn(){
    calls.clear() replies.clear()
    draw() button("refresh").on_click()
    assert(calls[0].service=="hagency.intent.pending")
    answer(0,{commands:[]})
    let get=index_of("hagency.personal_agents.get")
    assert(get>0 && calls[get].args.id=="agent_a")
    return get
}
let get=reload()
assert(H.personal_draft==nil && H.personal_mode=="detail" && H.personal_detail==detail)
answer(get,{protocol:"hagency-personal-settings-v1" agent:{id:"foreign"}})
assert(H.personal_detail==detail && H.notice!="")
get=reload()
let fresh={protocol:"hagency-personal-settings-v1" agent:{id:"agent_a" displayName:"Personal A" state:"active" generation:4 executionDeviceId:"device_a"} settings:detail.settings}
answer(get,fresh)
assert(H.personal_detail.agent.id=="agent_a" && H.personal_detail.agent.generation==4)'''),
  'observe_review_cancel':('H.personal_detail=detail detail.settings.observation=nil','''button("personal_observe").on_click()
assert(H.personal_mode=="observe_review" && calls.len()==0)
draw()
button("personal_observe_cancel").on_click()
assert(H.personal_mode=="detail" && H.personal_draft==nil && calls.len()==0)'''),
  'observe_review':('H.personal_detail=detail detail.settings.observation=nil A.review_personal_observation()','''assert(button("personal_observe_submit")!=nil && button("personal_submit")==nil && calls.len()==0)
button("personal_observe_submit").on_click()
assert(calls[0].service=="hagency.intent.new")
answer(0,{commandId:"original_observation"})
assert(calls[1].service=="hagency.personal_agents.observe" && calls[1].args.commandId=="original_observation" && calls[1].args.agentId=="agent_a" && calls[1].args.expectedGeneration==3)'''),
  'observe_cancel':('H.personal_detail=detail A.review_personal_observation()','''button("personal_observe_cancel").on_click()
assert(H.personal_mode=="detail" && H.personal_draft==nil && calls.len()==0)'''),
  'observe_generation_changed':('H.personal_detail=detail A.review_personal_observation() row.generation=4','''A.submit_personal_observation()
assert(calls.len()==0)'''),
  'observe_offline':('H.personal_detail=detail detail.settings.online=false','''assert(!button("personal_observe").enabled)
A.review_personal_observation()
assert(calls.len()==0 && H.personal_draft==nil)'''),
  'observe_recorded':('H.personal_detail=detail H.personal_observed={agentId:"agent_a" observed:true}','''assert(feedback()==A.t("Sync requested. Refresh in a moment to see the latest settings.","已请求同步，稍后刷新即可看到最新设置。"))
assert(has(feedback()))'''),
  'saved_policy_invalidates_old_observation_notice':('H.personal_observed={agentId:"agent_a" observed:true} A.personal_saved(saved) H.personal_detail=detail detail.settings.observation=nil','''assert(H.personal_observed==nil && H.personal_result.policyRevision==5)
assert(!has(A.t("Sync requested. Refresh in a moment to see the latest settings.","已请求同步，稍后刷新即可看到最新设置。")))
assert(has(A.t("Saved. The device applies it shortly; refresh to see it.","已保存。设备很快会应用，刷新即可看到。")))
assert(has(A.t("The device hasn’t reported its settings yet. Sync below.","设备尚未上报设置，请在下方同步。")))'''),
  'historical_result':('H.personal_result=saved H.personal_detail=detail','''assert(has(A.t("Saved. The device applies it shortly; refresh to see it.","已保存。设备很快会应用，刷新即可看到。")))
button("settings_feedback_done").on_click()
assert(H.personal_result==nil && calls.len()==0)'''),
}
RETRY='''H.personal_detail=detail H.personal_draft={tokens:"250"}
H.command={service:"hagency.personal_agents.policy.save" args:{commandId:"original" agentId:"agent_a" expectedGeneration:3 expectedRevision:4}}
A.retry_command()
assert(calls[0].service=="hagency.personal_agents.policy.save" && calls[0].args.commandId=="original")
'''
OUTCOMES={
  'success':'''answer(0,saved)
assert(H.command==nil && H.personal_result.policyRevision==5)
let ack=index_of("hagency.intent.acknowledge")
assert(ack>0 && calls[ack].args.commandId=="original")
assert(index_of("hagency.personal_agents.get")>ack && calls[index_of("hagency.personal_agents.get")].args.id=="agent_a")''',
  # The outcome is unknown: the original request stays for replay, nothing is acknowledged,
  # and the settings stay on screen without letting another edit start.
  'unknown':'''refuse(0,"management_outcome_unknown")
assert(H.command.args.commandId=="original" && H.personal_draft==nil && H.personal_mode=="detail")
assert(count("hagency.intent.acknowledge")==0 && H.local_failure=="" && !A.personal_can_edit())''',
  'unsupported_after_send':'''refuse(0,"configuration_unsupported")
assert(H.command.args.commandId=="original" && H.personal_draft==nil)
assert(count("hagency.intent.acknowledge")==0 && !A.personal_can_edit())''',
  # A refusal that applied nothing releases the original and keeps the draft to try again.
  'conflict':'''refuse(0,"local_revision_conflict")
assert(H.command==nil)
let ack=index_of("hagency.intent.acknowledge")
assert(ack>0 && calls[ack].args.commandId=="original")
assert(H.local_failure=="hagency.personal_agents.policy.save" && H.local_failure_code=="local_revision_conflict" && H.local_kept.tokens=="250")
assert(index_of("hagency.personal_agents.get")>ack)''',
}
EXTRA={
  'native-recovery':'''A.recover_native({commandId:"original" operation:"personal_agent_policy"})
assert(calls[0].service=="hagency.intent.retry" && calls[0].args.commandId=="original")
answer(0,{operation:"personal_agent_policy" data:saved})
assert(H.personal_result.policyRevision==5 && H.page=="personal_agent" && H.command==nil)
let ack=index_of("hagency.intent.acknowledge")
assert(ack>0 && calls[ack].args.commandId=="original" && index_of("hagency.personal_agents.get")>0)''',
  'observation-unknown-classification':'''H.personal_detail=detail H.personal_draft={agentId:"agent_a"}
H.command={service:"hagency.personal_agents.observe" args:{commandId:"original_observation" agentId:"agent_a" expectedGeneration:3}}
A.retry_command()
assert(calls[0].args.commandId=="original_observation")
refuse(0,"local_revision_conflict")
assert(H.command.args.commandId=="original_observation" && count("hagency.intent.acknowledge")==0)
assert(!A.personal_not_applied("hagency.personal_agents.observe","configuration_unsupported"))
assert(A.personal_not_applied("hagency.personal_agents.policy.save","local_revision_conflict"))''',
  'native-observation-recovery':'''A.recover_native({commandId:"original_observation" operation:"personal_agent_observation"})
assert(calls[0].service=="hagency.intent.retry" && calls[0].args.commandId=="original_observation")
answer(0,{operation:"personal_agent_observation" data:{agentId:"agent_a" observed:true}})
assert(H.personal_observed.observed && H.page=="personal_agent" && H.command==nil)
let ack=index_of("hagency.intent.acknowledge")
assert(ack>0 && calls[ack].args.commandId=="original_observation" && index_of("hagency.personal_agents.get")>0)''',
  'personal-unknown-does-not-inherit-resource-failures':'''for code in ["invalid_management_arguments","management_revision_changed","management_resource_name_changed"] {
calls.clear() replies.clear()
H.command={service:"hagency.personal_agents.policy.save" args:{commandId:"original" agentId:"agent_a" expectedGeneration:3 expectedRevision:4}}
A.retry_command()
refuse(0,code)
assert(H.command.args.commandId=="original" && count("hagency.intent.acknowledge")==0)
}''',
}

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    s=(APP/'bundle/main.splash').read_text()
    pages=page(s,'        if H.page == "personal_agents" {View{')+'\n'+page(s,'        if H.page == "personal_agent" {View{')
    bar=render_body(s,'    page_bar := View{width:Fill height:Fit flow:Down clip_y:false on_render:||{\n','\n    }}\n    notice :=')
    start=s.index('alert_layer := View{width:Fill height:Fill flow:Down align:Align{y:1.0} new_batch:true on_render:||{\n')
    alert=s[s.index('\n',start)+1:s.rindex('\n}}')]
    setup=SETUP.replace('@@PAGES@@',pages).replace('@@BAR@@',bar).replace('@@ALERT@@',alert)
    results=[]
    def run(name,script):
        path=a.output/(name+'.splash');path.write_text(script+'\ntrue\n')
        r=subprocess.run([str(a.vm.resolve()),'eval',str(path)],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
        (a.output/(name+'.log')).write_text(r.stdout);results.append({'case':name,'passed':r.returncode==0})
    for language in ['en','zh-CN']:
        prefix=fixture(s+'\nmod.personal_settings_actions=A\n',language)+setup
        for name,(state,checks) in CASES.items():run(f'{name}-{language}',prefix+state+'\ndraw()\n'+checks)
        for outcome,check in OUTCOMES.items():run(f'saved-{outcome}-{language}',prefix+RETRY+check)
        for name,check in EXTRA.items():run(f'{name}-{language}',prefix+check)
    (a.output/'report.json').write_text(json.dumps(results,indent=2)+'\n')
    print(json.dumps({'passed':sum(r['passed'] for r in results),'total':len(results),'failed':[r['case'] for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))

if __name__=='__main__':main()
