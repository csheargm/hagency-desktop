#!/usr/bin/env python3
"""A retired local Agent reads as retired, is neither started nor messaged, and a
failed status read ends in a state that a refresh recovers (#352).

Evaluates the shipped bundle in the pinned Splash VM, in EN/CN. The host's list
and status replies are fixtures; the Agent detail page's own source is drawn to
check its controls. No pixels are checked.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture

SETUP='''
let H=mod.hagency let A=mod.retired_local_actions
let calls=[] let replies=[]
host.request=fn(service,args,done){calls.push({service:service args:args}) replies.push(done)}
A.redraw=fn(){return nil}
A.save=fn(){return true}
H.ready=true H.needs_signin=false H.command=nil H.busy=false H.reading=false H.notice=""
H.session={account:"@me:test" device:"device" features:[] localAgentsHere:true localAgentsNeed:""}
let count=fn(service){let n=0 for c in calls {if c.service==service {n=n+1}} return n}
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
let draw=fn(){texts.clear() let root=View{@@DETAIL@@} collect(root) return root}
let starting={here:true agentId:"l1" service:{state:"starting"} chat:{roomId:"!dm:test" encrypted:false} rooms:[] resetLocalTime:"08:00"}
let open_detail=fn(state,status){
    H.page="personal_agent" H.personal_id="l1" H.personal_mode="detail" H.local_pending="" H.local_confirm="" H.local_discard="" H.local_error=""
    H.personal_detail={agent:{id:"l1" displayName:"Kilo Bot" state:state generation:1 executionDeviceId:"device"} settings:{online:true supported:false observation:nil observedAtLocal:nil}}
    H.local_status=status
}
'''
CASES={
    'list_row_retired_wins_over_service':'''let retired=A.t("Retired","已停用")
assert(A.my_local_state({state:"retired" local:nil})==retired)
assert(A.my_local_state({state:"retired" local:starting})==retired)
assert(A.my_local_state({state:"retiring" local:starting})==A.t("Retiring","正在停用"))
// The host's copy of the record decides when the list row has no state.
assert(A.my_local_state({state:"active" local:{here:true agentState:"retired" service:{state:"starting"}}})==retired)
assert(A.my_local_state({state:"active" local:starting})==A.t("Starting","正在启动")+A.t(" · This device"," · 本机"))''',
    'retired_agent_is_not_named_as_running_here':'''H.local_list=[{id:"l1" displayName:"kilo bot" state:"retired" local:starting} {id:"l2" displayName:"lima bot" state:"active" local:starting}]
assert(A.my_local_names()=="lima bot")''',
    'failed_status_read_ends_unavailable':'''A.load_local_list()
assert(calls[0].service=="hagency.personal_agents.list")
replies[0]({is_ok:true data:{protocol:"hagency-personal-settings-v1" items:[{id:"l1" displayName:"Kilo Bot" state:"active"} {id:"l2" displayName:"Lima Bot" state:"active"}] nextAfter:nil}})
assert(count("hagency.personal_agents.status")==2)
replies[1]({is_ok:false error:"service_unavailable"})
replies[2]({is_ok:true data:starting})
assert(H.local_list[0].local!=nil && H.local_list[0].local.service.state=="unknown" && !H.local_list[0].local.here)
assert(A.my_local_state(H.local_list[0])==A.t("Status unavailable","状态不可用"))
assert(A.my_local_names()=="Lima Bot")
// Refresh reads the list and every status again. Each row keeps its last status
// until the new one lands, so the 5-second re-read does not flash "Checking…".
calls.clear() replies.clear() A.load_local_list()
replies[0]({is_ok:true data:{protocol:"hagency-personal-settings-v1" items:[{id:"l1" displayName:"Kilo Bot" state:"active"}] nextAfter:nil}})
assert(count("hagency.personal_agents.status")==1)
assert(H.local_list[0].local.service.state=="unknown" && A.my_local_state(H.local_list[0])==A.t("Status unavailable","状态不可用"))
replies[1]({is_ok:true data:starting})
assert(H.local_list[0].local.service.state=="starting")''',
    'retired_detail_neither_starts_nor_messages':'''open_detail("retired",starting)
A.local_open_chat() A.local_toggle_service()
assert(calls.len()==0)
open_detail("active",{here:true agentId:"l1" agentState:"retiring" service:{state:"starting"} chat:{roomId:"!dm:test" encrypted:false} rooms:[]})
A.local_open_chat() A.local_toggle_service()
assert(calls.len()==0)
open_detail("active",starting)
A.local_open_chat() assert(count("hagency.personal_agents.chat.open")==1)
A.local_toggle_service() assert(count("hagency.personal_agents.service")==1)''',
    'retired_detail_draws_disabled_controls':'''open_detail("retired",starting)
let root=draw()
assert(has(A.t("Retired","已停用")) && !has(A.t("Starting","正在启动")))
assert(has(A.t("A retired Agent no longer replies.","已停用的 Agent 不再回复。")))
assert(find(root,"local_chat").enabled==false && find(root,"local_service")==nil)
let retire_note=A.t("A retired Agent permanently stops serving every room.","停用后，此 Agent 将永久停止在所有房间中的服务。")
assert(find(root,"local_retire")==nil && !has(retire_note))
open_detail("active",{here:true agentId:"l1" agentState:"retiring" service:{state:"starting"} chat:{roomId:"!dm:test" encrypted:false} rooms:[]})
root=draw()
assert(has(A.t("Retiring","正在停用")))
assert(find(root,"local_retire")==nil && !has(retire_note))
open_detail("active",starting)
root=draw()
assert(find(root,"local_chat").enabled==true && find(root,"local_service")!=nil)
assert(find(root,"local_retire")!=nil && has(retire_note))''',
    'retired_detail_blocks_editing_and_sync':'''open_detail("active",starting)
H.personal_detail.settings.supported=true H.personal_detail.settings.observation={}
assert(A.personal_can_edit() && A.personal_can_observe())
for state in ["retired","retiring"] {
    H.personal_detail.agent.state=state
    assert(!A.personal_can_edit() && !A.personal_can_observe())
}
H.personal_detail.agent.state="active"
H.local_status={agentState:"retiring"}
assert(!A.personal_can_edit() && !A.personal_can_observe())''',
    # A status without `detail` (an older host, a failed read) shows the state alone.
    'service_detail_is_optional':'''assert(A.local_detail(nil)=="" && A.local_detail(starting)=="" && A.local_detail({here:false})=="")
assert(A.local_detail({here:true service:{state:"unknown"}})=="")
assert(A.local_detail({service:{state:"attention" detail:""}})=="")
assert(A.local_detail({service:{state:"attention" detail:"provider login expired"}})==" · provider login expired")''',
    'retired_error_is_worded':'assert(A.local_reason("personal_agent_retired")==A.t("This Agent is retired. It can’t be started or messaged.","此 Agent 已停用，无法启动或发消息。"))',
}

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    source=(APP/'bundle/main.splash').read_text()
    start=source.index('        if H.page == "personal_agent" {View{')
    detail=source[start:source.index('        if H.page == "projects" && A.projects_enabled()',start)]
    results=[]
    for language in ['en','zh-CN']:
        prefix=fixture(source+'\nmod.retired_local_actions=A\n',language)
        for name,case in CASES.items():
            script=a.output/f'{language}-{name}.splash'
            script.write_text(prefix+SETUP.replace('@@DETAIL@@',detail)+case+'\ntrue\n')
            r=subprocess.run([str(a.vm.resolve()),'eval',str(script)],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
            script.with_suffix('.log').write_text(r.stdout)
            results.append({'case':name,'language':language,'passed':r.returncode==0})
    (a.output/'report.json').write_text(json.dumps({'checks':results},indent=2)+'\n')
    print(json.dumps({'passed':sum(r['passed'] for r in results),'total':len(results),'failed':[r for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))
if __name__=='__main__':main()
