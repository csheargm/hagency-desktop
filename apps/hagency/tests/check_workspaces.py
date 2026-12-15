#!/usr/bin/env python3
"""Exercise shipped workspace screens, review and exact-command recovery.

Uses the pinned VM with inert widgets; native window acceptance is separate.
"""
import argparse
import json
import subprocess
from pathlib import Path
from check_full_bundle import APP, fixture as bundle_fixture

p = argparse.ArgumentParser()
p.add_argument('vm', type=Path)
p.add_argument('--output', type=Path, required=True)
a = p.parse_args()
a.output.mkdir(parents=True, exist_ok=True)
source = (APP / 'bundle/main.splash').read_text()


def page_slice(start, end):
    begin = source.index(start)
    return source[begin:source.index(end, begin)]


# The workspace page, and Health & Recovery, which now lists the workspaces.
pages = page_slice('        if H.page=="workspace" {View{', '        if H.page=="web_overview"{')
pages += page_slice('        if H.page=="health_hub" {View{', '        if H.page=="resource_alert" {View{')
# The whole shipped bundle is evaluated; these checks run in its scope. Only the edges a
# VM run cannot provide are replaced: drawing, the on-disk saved command and the host
# transport. A.request/A.submit record the call and keep its callback for the test to
# answer; A.retry_command, A.recover_native and every view and handler are the shipped ones.
SETUP = '''
// Widget-prelude names the shared fixture does not stub.
let Ellipsis=0
let ui={content:{scroll_to:fn(name){} reset_scroll:fn(){}}}
H.calls=[] H.callback=nil H.host_callback=nil H.ack=nil
host.request=fn(service,args,done){H.calls.push({service:service args:args}) H.host_callback=done}
A.redraw=fn(){}
A.save=fn(){return true}
A.request=fn(service,args,done){H.calls.push({service:service args:args}) H.callback=done}
A.acknowledge=fn(id){H.ack=id}
A.submit=fn(service,args){H.calls.push({service:service args:args})}
H.ready=true H.needs_signin=false H.busy=false H.reading=false H.command=nil H.notice="" H.entry_role="owner"
H.session={account:"@owner:test" device:"device" features:[]}
let texts=[]
let buttons={}
let collect=fn(value){
    if !value.is_object(){return}
    let {text=""}=value
    if text != "" {texts.push(text)}
    for i key child in value {
        buttons[key.to_string()]=child
        collect(child)
    }
}
let has=fn(text){for value in texts {if value == text {return true}} return false}
let button=fn(id){let found=nil for key value in buttons {if key == id {found=value}} return found}
'''
fixture = '''
H.page="workspace" H.workspace_resource="resource" H.workspace_id="workspace" H.workspace_after="" H.workspace_list=nil H.workspace_detail=nil H.workspace_review=nil H.workspace_mode="detail" H.workspace_files=nil H.ack=nil H.needs_signin=false
let row={resourceId:"resource" workspaceId:"workspace" dirty:true activeLeases:0 quarantined:false sharedResourceCount:1 releaseBlock:nil lastReleasedAt:nil revision:"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
let page={resourceId:"resource" workspaces:[row] nextAfter:nil}
let result={workspace:row.to_json().parse_json() cleared:true}
result.workspace.dirty=false result.workspace.lastReleasedAt=12345 result.workspace.revision="bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
let command={service:"hagency.workspaces.clear_dirty" args:{commandId:"original" resourceId:"resource" workspaceId:"workspace" expectedRevision:row.revision}}
// The workspace list is now a section of Health & Recovery: open it as the app does,
// answer its alerts and interrupted-task reads, then give the workspaces read the reply
// under test. Only the calls made after it has loaded are then counted.
let hub=fn(reply){
    A.open_workspaces("resource","")
    assert(H.page=="health_hub" && H.calls[0].service=="hagency.alerts.list")
    H.host_callback({is_ok:true data:{resourceId:"resource" alerts:[] nextAfter:nil}})
    assert(H.calls[1].service=="hagency.stopped.list")
    H.host_callback({is_ok:true data:{resourceId:"resource" dispatches:[] nextAfter:nil}})
    assert(H.calls[2].service=="hagency.workspaces.list" && H.calls[2].args.resourceId=="resource" && H.calls[2].args.after=="")
    H.host_callback(reply)
    H.calls.clear()
}
'''
views = {
    'loading': ('H.busy=true', 'assert(!has(A.t("Couldn’t load this workspace","暂时无法读取这个工作区"))) assert(button("workspace_refresh")==nil && button("workspace_review")==nil)'),
    'unavailable': ('', 'assert(has(A.t("Couldn’t load this workspace","暂时无法读取这个工作区"))) assert(button("workspace_review")==nil) button("workspace_refresh").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.workspaces.get" && H.calls[0].args.workspaceId=="workspace")'),
    'list_empty': ('page.workspaces=[] hub({is_ok:true data:page})', 'assert(has(A.t("No workspaces recorded","没有工作区记录"))) assert(button("workspace_list_open")==nil)'),
    'list_unavailable': ('hub({is_ok:false error:"management_busy"})', 'assert(has(A.t("Couldn’t load workspaces","暂时无法读取工作区"))) assert(!has(A.t("No workspaces recorded","没有工作区记录"))) button("workspace_list_refresh").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.workspaces.list" && H.calls[0].args.resourceId=="resource")'),
    'list_open': ('hub({is_ok:true data:page})', 'button("workspace_list_open").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.workspaces.get" && H.calls[0].args.workspaceId=="workspace")'),
    'list_next': ('page.nextAfter="cursor" hub({is_ok:true data:page})', 'button("workspace_list_next").on_click() assert(H.calls[0].args.after=="cursor")'),
    'list_first': ('page.nextAfter="cursor" hub({is_ok:true data:page})', 'A.open_workspaces("resource","cursor") H.host_callback({is_ok:true data:{resourceId:"resource" alerts:[] nextAfter:nil}}) H.host_callback({is_ok:true data:{resourceId:"resource" dispatches:[] nextAfter:nil}}) assert(H.calls[2].service=="hagency.workspaces.list" && H.calls[2].args.after=="")'),
    'detail': ('H.workspace_detail=row', 'assert(has(A.t("Workspace needs review","工作区需要你检查"))) assert(button("workspace_confirm")==nil) button("workspace_review").on_click() assert(H.workspace_mode=="review" && H.calls.len()==0)'),
    'clean': ('H.workspace_detail=row row.dirty=false', 'assert(has(A.t("Nothing to do. New tasks can use it.","无需操作，新的任务可以使用它。"))) assert(button("workspace_review")==nil) A.review_workspace() assert(H.workspace_mode=="detail")'),
    'quarantine': ('H.workspace_detail=row row.quarantined=true row.releaseBlock="inspection_required"', 'assert(button("workspace_review")==nil) assert(has(A.workspace_error("management_workspace_inspection_required"))) A.review_workspace() assert(H.workspace_review==nil)'),
    'active': ('H.workspace_detail=row row.activeLeases=1 row.releaseBlock="active_execution"', 'assert(button("workspace_review")==nil) assert(has(A.workspace_error("management_workspace_active"))) A.review_workspace() assert(H.workspace_review==nil)'),
    'quarantine_with_lease': ('H.workspace_detail=row row.activeLeases=1 row.quarantined=true row.releaseBlock="inspection_required"', 'assert(button("workspace_review")==nil) assert(has(A.workspace_error("management_workspace_inspection_required"))) assert(!has(A.workspace_error("management_workspace_active"))) assert(button("workspace_stopped")!=nil)'),
    'shared': ('H.workspace_detail=row row.sharedResourceCount=2 row.releaseBlock="shared_resource_authority"', 'assert(button("workspace_review")==nil) A.review_workspace() assert(H.workspace_review==nil)'),
    'review': ('H.workspace_detail=row A.review_workspace()', 'assert(has(A.t("New tasks can use it again. This doesn’t undo file changes or restart a task.","新的任务可以再次使用它；这不会撤销文件修改，也不会重新启动任务。"))) button("workspace_confirm").on_click() assert(H.calls.len()==1 && H.calls[0].service==command.service && H.calls[0].args.expectedRevision==row.revision)'),
    'cancel': ('H.workspace_detail=row A.review_workspace()', 'button("workspace_cancel").on_click() assert(H.workspace_mode=="detail" && H.workspace_review==nil && H.calls.len()==0)'),
    'pending': ('H.workspace_detail=row A.review_workspace() H.command=command', 'assert(!button("workspace_confirm").enabled) button("workspace_confirm").on_click() assert(H.calls.len()==0)'),
    'result': ('A.workspace_received(result)', 'assert(has(A.t("Ready to Use Again","工作区可以再次使用"))) assert(button("workspace_review")==nil && button("workspace_confirm")==nil) button("workspace_result_done").on_click() assert(H.page=="health_hub" && H.calls.len()==1 && H.calls[0].service=="hagency.alerts.list" && H.calls[0].args.resourceId=="resource")'),
}
callbacks = {
    'valid_detail': 'A.open_workspace("resource","workspace") H.callback(row) assert(H.workspace_detail.dirty)',
    'wrong_resource': 'A.open_workspace("resource","workspace") row.resourceId="other" H.callback(row) assert(H.workspace_detail==nil && H.notice!="")',
    'wrong_workspace': 'A.open_workspace("resource","workspace") row.workspaceId="other" H.callback(row) assert(H.workspace_detail==nil && H.notice!="")',
    'malformed': 'A.open_workspace("resource","workspace") H.callback({resourceId:"resource"}) assert(H.workspace_detail==nil && H.notice!="")',
    'negative_lease': 'A.open_workspace("resource","workspace") row.activeLeases=-1 H.callback(row) assert(H.workspace_detail==nil && H.notice!="")',
    'string_dirty': 'A.open_workspace("resource","workspace") row.dirty="false" H.callback(row) assert(H.workspace_detail==nil && H.notice!="")',
    'inconsistent_gate': 'A.open_workspace("resource","workspace") row.quarantined=true H.callback(row) assert(H.workspace_detail==nil && H.notice!="")',
    'late_page': 'A.open_workspace("resource","workspace") H.page="overview" H.callback(row) assert(H.workspace_detail==nil)',
    'late_workspace': 'A.open_workspace("resource","workspace") H.workspace_id="other" H.callback(row) assert(H.workspace_detail==nil)',
    'list_scope': 'row.resourceId="other" hub({is_ok:true data:page}) assert(H.health.workspaces.state=="error" && H.health.workspaces.error=="management_invalid_result" && H.health.workspaces.items.len()==0)',
    'list_malformed': 'page.workspaces=[nil] hub({is_ok:true data:page}) assert(H.health.workspaces.state=="error" && H.health.workspaces.error=="management_invalid_result" && H.health.workspaces.items.len()==0)',
    'stale_review': 'H.workspace_detail=row A.review_workspace() row.revision="changed" A.submit_workspace() assert(H.calls.len()==0)',
    'scope_changed': 'H.workspace_detail=row A.review_workspace() H.workspace_resource="other" A.submit_workspace() assert(H.calls.len()==0)',
    'became_active': 'H.workspace_detail=row A.review_workspace() row.activeLeases=1 A.submit_workspace() assert(H.calls.len()==0)',
    'lost_reply': 'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_outcome_unknown"}) assert(H.command.args.commandId=="original" && H.ack==nil)',
    'authority_loss': 'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_access_required"}) assert(H.command.args.commandId=="original" && H.ack==nil)',
    'conflict': 'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_revision_conflict"}) assert(H.command==nil && H.workspace_detail==nil && H.ack=="original")',
    'inspection_refusal': 'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_workspace_inspection_required"}) assert(H.command==nil && H.workspace_detail==nil && H.ack=="original")',
    'success': 'H.command=command A.retry_command() H.host_callback({is_ok:true data:result}) assert(H.command==nil && H.workspace_mode=="result" && !H.workspace_detail.dirty && H.ack=="original")',
    'wrong_success': 'H.command=command A.retry_command() result.workspace.dirty=true H.host_callback({is_ok:true data:result}) assert(H.command.args.commandId=="original" && H.ack==nil)',
    'save_failed': 'A.save=fn(){return false} H.command=command A.retry_command() H.host_callback({is_ok:true data:result}) assert(H.workspace_mode=="result" && H.ack==nil)',
    'restart': 'A.recover_native({operation:"clear_workspace_dirty" commandId:"original" input:command.args}) H.callback({operation:"clear_workspace_dirty" data:result}) assert(H.workspace_mode=="result" && H.ack=="original" && H.calls.len()==1)',
    'wrong_restart': 'H.command=command A.recover_native({operation:"clear_workspace_dirty" commandId:"original" input:command.args}) result.workspace.workspaceId="other" H.callback({operation:"clear_workspace_dirty" data:result}) assert(H.command.args.commandId=="original" && H.ack==nil)',
}
records = []
for lang, language in [('en', 'en'), ('zh', 'zh-CN')]:
    cases = {name: state + '\nlet root=View{' + pages + '}\ncollect(root)\n' + check for name, (state, check) in views.items()}
    cases.update(callbacks)
    for name, check in cases.items():
        script = a.output / (name + '-' + lang + '.splash')
        script.write_text(bundle_fixture(source + SETUP + fixture + check + '\n', language) + 'true\n')
        r = subprocess.run([str(a.vm.resolve()), 'eval', str(script)], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        script.with_suffix('.log').write_text(r.stdout)
        records.append({'case': name + '-' + lang, 'passed': r.returncode == 0})
(a.output / 'report.json').write_text(json.dumps(records, indent=2) + '\n')
print(json.dumps({'passed': sum(x['passed'] for x in records), 'total': len(records), 'failed': [x['case'] for x in records if not x['passed']]}))
raise SystemExit(not all(x['passed'] for x in records))
