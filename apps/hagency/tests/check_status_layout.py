#!/usr/bin/env python3
"""Check actual setup/connection trees after layout edits; no native rendering.

Evaluates the whole shipped bundle in the pinned Splash VM, in EN/CN, and draws
the project setup page and both server-connection pages (the owner's sub-page
and everyone else's card) from the bundle's own source. Actions the pages call
are recorded, so only the layout, roles and navigation are checked here.
"""
import argparse
import json
from pathlib import Path
import subprocess
from check_full_bundle import APP,fixture

def page(source,anchor):
    start=source.index(anchor)
    return source[start:source.index('\n        if H.page',start+1)]

SETUP='''
let H=mod.hagency let A=mod.status_layout_actions
let calls=[]
host.request=fn(service,args,done){calls.push({service:service args:args})}
A.redraw=fn(){return nil}
A.save=fn(){return true}
H.ready=true H.needs_signin=false H.busy=false H.reading=false H.command=nil H.notice=""
H.page="project_setup" H.entry_role="manager" H.confirm=""
H.session={account:"@manager:test" device:"device" deviceGeneration:2 canAdmitResources:false features:["project-requests-v1","project-setup-v1"]}
H.connection_project=nil H.project_selected={id:"project" managerMxid:"@manager:test" name:"Project with a deliberately long descriptive name for context"}
H.setup_confirmation=nil H.setup_recover_hint=false H.setup_admin="" H.setup_space="" H.setup_room=""
H.setup_progress={readiness:{projectId:"project" setup:nil administrator:{mxid:"@admin:test"} eligibleAllocation:nil matrixReady:false capacityReady:false canAssignAdministrator:false canBegin:false canConfirm:false canCancel:false canRebase:false blockingReason:"live_reservation_required"} localHistory:false space:nil room:nil pendingCommands:[] failedCommands:[] blocker:nil}
H.selected={contribution:{id:"connection" resourceId:"pool" label:"Named server contribution" state:"admitted" revision:7 verification:{status:"expired"} ownerMxid:"@owner:test" coordinatorMxid:"@owner:test" executorDeviceId:"device" executorGeneration:2 runtime:"codex" capabilities:["coding","documentation"]} request:{canDecide:false approverMxid:"@admin:test"}}
H.connection_capacity={id:"connection" epoch:1 state:"ready" pool:{publishedTokens:nil grantRevision:nil}}
H.ux.connectionDiagnostics="" H.ux.connectionId="connection" H.details_open=""
// The pages' actions are recorded; their own effects are checked elsewhere.
H.opened=nil H.prepared=nil H.prepared_id=nil H.applied=nil H.resumed=nil H.verified=nil H.revoked=nil H.decided=nil
A.open_project=fn(id){H.opened=id}
A.setup_prepare=fn(action,id){H.prepared=action H.prepared_id=id}
A.setup_apply=fn(){H.applied=true}
A.readmission_enabled=fn(){return false}
A.resume=fn(row){H.resumed=row.id}
A.verify=fn(row){H.verified=row.id}
A.revoke=fn(){H.revoked=true}
A.decide=fn(approve){H.decided=approve}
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
let setup_view=fn(){return View{@@SETUP@@}}
let connection_view=fn(){return View{@@OWNER@@
@@CONNECTION@@}}
let draw=fn(){texts.clear() let root=if H.page=="project_setup" {setup_view()} else {connection_view()} collect(root) return root}
'''
CASES={
  'setup_readonly':('', '''assert(has(A.t("Project setup","项目设置")))
assert(has(H.project_selected.name))
assert(has(A.t("Room creation has not begun","尚未开始创建房间")))
assert(find(root,"setup_assign") == nil && find(root,"setup_begin") == nil)
find(root,"setup_back").on_click()
assert(H.opened == "project")'''),
  'legacy_assignment_is_hidden':('H.setup_progress.readiness.canAssignAdministrator=true','''assert(find(root,"setup_assign") == nil)
assert(find(root,"setup_admin_input") == nil)
assert(find(root,"setup_begin") == nil)'''),
  'setup_confirmation':('H.confirm="project_setup" H.setup_confirmation={title:"Update project requirements" detail:"@manager:test"}','''assert(has("Update project requirements"))
assert(find(root,"setup_assign") == nil)
find(root,"setup_confirmation_cancel").on_click()
assert(H.confirm == "" && H.setup_confirmation == nil)'''),
  'setup_unknown_saved':('H.setup_progress.pendingCommands=["original-command"]','''find(root,"setup_recover").on_click()
assert(H.prepared == "retry" && H.prepared_id == "original-command")
assert(find(root,"setup_begin") == nil)'''),
  # Projects are off in the shipped bundle (the Agent manager replaced them), so a
  # connection opened from a project neither returns to it nor names it.
  'connection_context':('H.page="action" H.connection_project="project"','''assert(!A.projects_enabled())
assert(find(root,"connection_project_back") == nil && !has(H.project_selected.name))
assert(has("Named server contribution"))
assert(has(A.t("Admission approved · check record needs updating","已批准加入 · 检查记录待更新")))
assert(!has(A.t("Waiting for the resource owner to verify from their enrolled device.","等待资源主人使用登记的设备验证连接。")))
find(root,"connection_diagnostics").on_click()
root=draw()
assert(has(A.t("Waiting for the resource owner to verify from their enrolled device.","等待资源主人使用登记的设备验证连接。")))
assert(find(root,"verify") == nil && find(root,"revoke") == nil && find(root,"approve") == nil && find(root,"owner_connection_back") == nil)
assert(calls.len() == 0)'''),
  'connection_direct':('H.page="action"','''assert(find(root,"connection_project_back") == nil)
assert(!has(H.project_selected.name))
assert(has("Named server contribution"))
assert(has(A.t("People and resource","人员与资源")))
assert(!has(A.t("Server & Publishing","服务器与发布")))'''),
  'connection_owner':('H.page="action" H.session.account="@owner:test"','''assert(find(root,"approve") == nil && find(root,"verify") == nil)
find(root,"connection_diagnostics").on_click()
root=draw()
find(root,"verify").on_click()
assert(H.verified == "connection")
find(root,"revoke").on_click()
assert(H.confirm == "revoke" && H.revoked == nil)'''),
  # Approval no longer asks a second time (dcc506e8); declining still does.
  'connection_decision':('H.page="action" H.selected.request.canDecide=true H.selected.contribution.state="pending_admission"','''assert(find(root,"verify") == nil && find(root,"revoke") == nil)
find(root,"reject").on_click()
assert(H.confirm == "reject" && H.decided == nil)
H.confirm="" root=draw()
find(root,"approve").on_click()
assert(H.decided == true && H.confirm == "")'''),
  # The owner's own server page, a sub-page of the pool.
  'connection_owner_route':('H.page="action" H.entry_role="owner" H.session.account="@owner:test"','''assert(has(A.t("Server & Publishing","服务器与发布")) && has("Named server contribution"))
assert(find(root,"connection_project_back") == nil && !has(A.t("People and resource","人员与资源")))
assert(A.sub_page() && find(root,"verify") == nil)
find(root,"connection_diagnostics").on_click()
root=draw()
find(root,"verify").on_click()
assert(H.verified == "connection")
find(root,"revoke").on_click()
assert(H.confirm == "revoke" && A.alert_kind() == "server_revoke" && H.revoked == nil)
H.confirm=""
A.sub_back()
assert(H.page == "resource_detail" && H.resource_id == "pool" && calls[calls.len()-1].service == "hagency.resources.get")'''),
  'connection_owner_decision':('H.page="action" H.entry_role="owner" H.session.account="@owner:test" H.selected.request.canDecide=true H.selected.contribution.state="pending_admission"','''assert(find(root,"verify") == nil && find(root,"revoke") == nil)
find(root,"reject").on_click()
assert(H.confirm == "reject" && A.alert_kind() == "server_reject" && H.decided == nil)
H.confirm="" root=draw()
find(root,"approve").on_click()
assert(H.decided == true && H.confirm == "")'''),
}

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);p.add_argument('--source',type=Path,default=APP/'bundle/main.splash')
    args=p.parse_args();args.output.mkdir(parents=True,exist_ok=True)
    src=args.source.read_text()
    setup=SETUP.replace('@@SETUP@@',page(src,'        if H.page == "project_setup" &&'))
    setup=setup.replace('@@OWNER@@',page(src,'        if H.page=="action" && H.entry_role=="owner" {'))
    start=src.index('        if H.page=="action" && H.selected==nil && H.entry_role!="owner" {')
    setup=setup.replace('@@CONNECTION@@',src[start:src.index('\n    }\n}\n\nmod.widgets.HagencyCard',start)])
    results=[]
    for language in ['en','zh-CN']:
        prefix=fixture(src+'\nmod.status_layout_actions=A\n',language)
        for name,(state,checks) in CASES.items():
            script=prefix+setup+state+'\nlet root=draw()\n'+checks+'\ntrue\n'
            path=args.output/f'{name}-{language}.splash';path.write_text(script)
            result=subprocess.run([str(args.vm.resolve()),'eval',str(path)],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
            (args.output/f'{name}-{language}.log').write_text(result.stdout)
            results.append({'case':f'{name}-{language}','passed':result.returncode==0})
    (args.output/'results.json').write_text(json.dumps(results,indent=2)+'\n')
    print(json.dumps({'passed':sum(r['passed'] for r in results),'total':len(results),'failed':[r for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))

if __name__=='__main__':main()
