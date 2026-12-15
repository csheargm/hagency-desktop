#!/usr/bin/env python3
"""Shipped alert views and callbacks in the pinned VM; no native pixel claims.

Evaluates the whole shipped bundle in EN/CN. A pool's alerts list inside Health
& Recovery (`health_hub`); one alert opens on its own page (`resource_alert`).
Both page subtrees are drawn from the bundle's own source, and host replies are
fixtures. Triage still sends the original revision under a fresh command ID.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture

def page(source,name):
    start=source.index('        if H.page=="'+name+'" {View{')
    return source[start:source.index('\n        if H.page==',start+1)]

SETUP='''
let H=mod.hagency let A=mod.resource_alert_actions
let calls=[] let replies=[]
host.request=fn(service,args,done){calls.push({service:service args:args}) replies.push(done)}
A.redraw=fn(){return nil}
A.save=fn(){return true}
H.ready=true H.needs_signin=false H.command=nil H.busy=false H.reading=false H.notice=""
H.resources=[] H.resource_detail=nil H.resource_id="" H.details_open=""
H.alert_resource="resource_original" H.alert_id="alert:original" H.alert_after="" H.alert_status=nil H.alert_note_after=0 H.alert_detail=nil H.alert_draft=nil H.alert_saved=nil
let row={id:"alert:original" resourceId:"resource_original" revision:"original_revision" summary:"Resource exceeded its declared ceiling" runbook:"Review commitments" impact:"Existing work remains authorized" recoveryCondition:"Drawn usage falls below the ceiling" status:"open" severity:"warning" occurrences:3 assignee:nil suppressUntil:nil lastSeen:"2026-10-18 00:00:00 UTC" next:["acknowledged","assigned","resolved","suppressed"]}
let list={resourceId:row.resourceId alerts:[row] nextAfter:nil}
let detail={alert:row notes:[{author:"@owner:test" text:"Checked usage" at:"2026-10-18 00:01:00 UTC"}] nextNote:nil}
let answer=fn(index,data){replies[index]({is_ok:true data:data})}
let count=fn(service){let n=0 for c in calls {if c.service==service {n=n+1}} return n}
let texts=[]
let collect=fn(value){
    if !value.is_object(){return}
    let {text=""}=value
    if text != "" {texts.push(text)}
    for i key child in value {collect(child)}
}
let has=fn(text){for value in texts {if value == text {return true}} return false}
let found=[]
let gather=fn(value,id){
    if !value.is_object(){return}
    for i key child in value {
        if key.to_string()==id {found.push(child)}
        gather(child,id)
    }
}
let all=fn(root,id){found.clear() gather(root,id) let out=[] for b in found {out.push(b)} return out}
let button=fn(root,id){let list=all(root,id) if list.len()==0 {return nil} return list[0]}
// The hub as A.health_open leaves it once its three reads have answered.
let hub_state=fn(alerts){
    let h=H.health
    H.page="health_hub" h.resource=row.resourceId h.workspace="" h.alerts.filter="open"
    h.alerts.state="ready" h.alerts.error="" h.alerts.items=alerts h.alerts.next=nil
    for kind in ["stopped","workspaces"] {let part=A.health_part(kind) part.state="ready" part.error="" part.items=[] part.next=nil}
}
// The pages are returned from a function: the review VM drops a `let` whose object
// body holds a multi-name destructuring `let`, as the alert page's body does.
let Ellipsis=0
let hub_view=fn(){return View{@@HUB@@}}
let alert_view=fn(){return View{@@ALERT@@}}
let draw_hub=fn(){texts.clear() let root=hub_view() collect(root) return root}
let draw_alert=fn(){texts.clear() let root=alert_view() collect(root) return root}
// The hub reads alerts, then interrupted tasks, then workspaces.
let finish_hub=fn(first){
    answer(first,{resourceId:H.health.resource dispatches:[] nextAfter:nil})
    answer(first+1,{resourceId:H.health.resource workspaces:[] nextAfter:nil})
    assert(!H.busy && H.health.stopped.state=="ready" && H.health.workspaces.state=="ready")
}
'''
CASES={
# Health & Recovery: the alert list.
'loading':'''A.health_open(row.resourceId,"open","")
assert(calls.len()==1 && calls[0].service=="hagency.alerts.list" && calls[0].args.resourceId==row.resourceId && calls[0].args.after=="")
assert(H.page=="health_hub" && H.busy && H.health.alerts.state=="loading")
let root=draw_hub()
assert(has(A.t("Checking this pool…","正在检查这个资源池…")))
assert(button(root,"alerts_refresh")==nil && !button(root,"alerts_open").enabled && !button(root,"alerts_all").enabled)''',
'error':'''A.health_open(row.resourceId,"open","")
replies[0]({is_ok:false error:"management_busy"})
assert(H.health.alerts.state=="error" && H.health.alerts.error=="management_busy")
assert(calls[1].service=="hagency.stopped.list" && calls[1].args.resourceId==row.resourceId) finish_hub(1)
let root=draw_hub()
assert(has(A.t("Couldn’t load alerts","暂时无法读取告警")) && has(A.read_error("management_busy")))
assert(!has(A.t("No alerts to handle","没有要处理的告警")) && !has(A.t("No alerts recorded","没有告警记录")))
let before=count("hagency.alerts.list")
button(root,"alerts_refresh").on_click()
assert(count("hagency.alerts.list")==before+1 && calls[calls.len()-1].args.resourceId==row.resourceId)''',
'empty':'''hub_state([])
assert(has_empty_open())''',
'open_detail':'''hub_state([row])
let root=draw_hub()
assert(has(A.alert_headline(row)) && has(A.alert_row_line(row)))
button(root,"alert_open").on_click()
assert(H.page=="resource_alert" && calls[0].service=="hagency.alerts.get" && calls[0].args.resourceId==row.resourceId && calls[0].args.id==row.id && calls[0].args.afterNote==0)''',
'next_page':'''hub_state([row]) H.health.alerts.next="alert:cursor"
let root=draw_hub()
button(root,"alerts_next").on_click()
assert(calls[0].service=="hagency.alerts.list" && calls[0].args.after=="alert:cursor" && calls[0].args.resourceId==row.resourceId)
answer(0,{resourceId:row.resourceId alerts:[] nextAfter:nil})
assert(H.health.alerts.items.len()==1 && H.health.alerts.next==nil)''',
'filter':'''let done={resourceId:row.resourceId id:"alert:done" revision:"r" summary:"Done" status:"resolved" severity:"warning" occurrences:1 next:["open"]}
hub_state([row,done]) H.health.alerts.filter="all" H.health.alerts.next="alert:cursor"
let root=draw_hub()
button(root,"alerts_open").on_click()
assert(H.health.alerts.filter=="open" && calls[0].service=="hagency.alerts.list" && calls[0].args.after=="" && H.health.alerts.items.len()==0)
answer(0,{resourceId:row.resourceId alerts:[row,done] nextAfter:nil})
let shown=A.health_alert_rows() assert(shown.len()==1 && shown[0].id==row.id)
root=draw_hub()
assert(all(root,"alert_open").len()==1 && has(A.health_others_line()))''',
'back_resource':'''hub_state([row])
A.sub_back()
assert(H.page=="resource_detail" && H.resource_id==row.resourceId && calls[0].service=="hagency.resources.get" && calls[0].args.id==row.resourceId)''',
# One alert's own page.
'all_actions':'''H.page="resource_alert" H.alert_detail=detail
let root=draw_alert()
let quick=A.alert_quick_states(row)
assert(quick.len()==3 && all(root,"alert_choose").len()==3)
for state in quick {assert(has(A.alert_tile_label(state)))}
// Assignment stays reachable as a reviewed draft.
A.choose_alert_action("assigned") root=draw_alert()
assert(has(A.alert_action("assigned")) && button(root,"alert_save")!=nil)''',
'detail':'''H.page="resource_alert" H.alert_detail=detail H.details_open="alert_server"
let root=draw_alert()
assert(has(row.summary) && has(row.impact) && has(row.runbook) && has(row.recoveryCondition))
H.details_open="alert:"+row.id root=draw_alert()
assert(has("Checked usage") && has(row.id))''',
'resolved':'''H.page="resource_alert" H.alert_detail=detail row.status="resolved" row.next=[]
let root=draw_alert()
assert(button(root,"alert_choose")==nil && button(root,"alert_save")==nil && button(root,"alert_note_open")==nil)''',
'review':'''H.page="resource_alert" H.alert_detail=detail A.choose_alert_action("assigned")
let root=draw_alert()
assert(has(A.alert_action("assigned")) && has(A.alert_action_hint("assigned")))
button(root,"alert_note").on_change("  Reviewed  ")
button(root,"alert_save").on_click()
assert(calls.len()==1 && calls[0].service=="hagency.intent.new")
answer(0,{commandId:"original"})
assert(H.command.service=="hagency.alerts.triage" && H.command.args.commandId=="original")
let call=calls[1]
assert(call.service=="hagency.alerts.triage" && call.args.commandId=="original" && call.args.id==row.id && call.args.resourceId==row.resourceId && call.args.expectedRevision==row.revision && call.args.to=="assigned" && call.args.note=="Reviewed")''',
'cancel':'''H.page="resource_alert" H.alert_detail=detail A.choose_alert_action("suppressed")
let root=draw_alert()
button(root,"alert_cancel").on_click()
assert(H.alert_draft==nil && calls.len()==0)''',
'pending_guard':'''H.page="resource_alert" H.alert_detail=detail A.choose_alert_action("assigned") H.command={service:"original" args:{commandId:"original"}}
let root=draw_alert()
assert(!button(root,"alert_save").enabled)
button(root,"alert_save").on_click()
assert(calls.len()==0 && H.command.service=="original")''',
'note_page':'''H.page="resource_alert" H.alert_detail=detail detail.nextNote=16 H.details_open="alert:"+row.id
let root=draw_alert()
button(root,"alert_notes_next").on_click()
assert(calls[0].service=="hagency.alerts.get" && calls[0].args.afterNote==16 && calls[0].args.id==row.id)''',
# Callbacks.
'late_list':'''A.health_open(row.resourceId,"open","")
H.busy=false
A.health_open("resource_other","open","")
answer(0,list)
assert(H.health.resource=="resource_other" && H.health.alerts.items.len()==0)''',
'wrong_resource':'''A.health_open(row.resourceId,"open","")
list.resourceId="other" answer(0,list)
assert(H.health.alerts.items.len()==0 && H.health.alerts.state=="error" && H.health.alerts.error=="management_invalid_result")''',
'late_detail':'''A.open_alert(row.resourceId,row.id,0) H.alert_id="other" answer(0,detail) assert(H.alert_detail==nil)''',
'valid_detail':'''A.open_alert(row.resourceId,row.id,0) answer(0,detail) assert(H.alert_detail.alert.id==row.id)''',
'illegal_action':'''H.alert_detail=detail A.choose_alert_action("open") assert(H.alert_draft==nil && calls.len()==0)''',
'stale_draft':'''H.page="resource_alert" H.alert_detail=detail A.choose_alert_action("assigned") row.revision="new_observation" A.submit_alert() assert(calls.len()==0 && H.alert_draft==nil && H.notice!="")''',
'busy_guard':'''H.busy=true A.open_alerts(row.resourceId,"",nil) A.health_open(row.resourceId,"open","") A.open_alert(row.resourceId,row.id,0) assert(calls.len()==0)''',
}
HELPERS='''let has_empty_open=fn(){
    draw_hub()
    return has(A.t("No alerts to handle","没有要处理的告警")) && !has(A.t("Couldn’t load alerts","暂时无法读取告警"))
}
'''

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    source=(APP/'bundle/main.splash').read_text()
    setup=SETUP.replace('@@HUB@@',page(source,'health_hub')).replace('@@ALERT@@',page(source,'resource_alert'))+HELPERS
    records=[]
    for language in ['en','zh-CN']:
        prefix=fixture(source+'\nmod.resource_alert_actions=A\n',language)
        for name,case in CASES.items():
            f=a.output/f'{language}-{name}.splash'
            f.write_text(prefix+setup+case+'\ntrue\n')
            r=subprocess.run([str(a.vm.resolve()),'eval',str(f)],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
            f.with_suffix('.log').write_text(r.stdout)
            records.append({'case':name,'language':language,'passed':r.returncode==0})
    (a.output/'report.json').write_text(json.dumps(records,indent=2)+'\n')
    print(json.dumps({'passed':sum(x['passed'] for x in records),'total':len(records),'failed':[x for x in records if not x['passed']]}))
    raise SystemExit(not all(x['passed'] for x in records))
if __name__=='__main__':main()
