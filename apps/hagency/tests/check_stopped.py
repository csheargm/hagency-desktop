#!/usr/bin/env python3
"""Evaluate shipped interrupted-task flows and original-command recovery in VM.
This is not native pixel, real provider or deployment acceptance.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture as bundle_fixture
p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
source=(APP/'bundle/main.splash').read_text()
def page_slice(start,end):
 begin=source.index(start);return source[begin:source.index(end,begin)]
# The interrupted-task page, and Health & Recovery, which now lists the interrupted tasks.
pages=page_slice('        if H.page=="stopped_task" {View{','        if H.page=="workspace" {View{')
hub=page_slice('        if H.page=="health_hub" {View{','        if H.page=="resource_alert" {View{')
# The whole shipped bundle is evaluated; these checks run in its scope. Only the edges a
# VM run cannot provide are replaced: drawing, the on-disk saved command and the host
# transport. A.request/A.submit record the call and keep its callback for the test to
# answer; A.retry_command, A.recover_native and every view and handler are the shipped ones.
SETUP='''
// Widget-prelude names the shared fixture does not stub.
let Ellipsis=0
let ui={content:{scroll_to:fn(name){} reset_scroll:fn(){}} stopped_confirm_review:{set_enabled:fn(v){}} stopped_missing:{set_text:fn(t){} set_visible:fn(v){}}}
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
fixture='''
H.page="stopped_task" H.stopped_resource="resource" H.stopped_engagement="engagement" H.stopped_dispatch="dispatch" H.stopped_workspace="" H.stopped_after="" H.stopped_offset=0 H.stopped_detail=nil H.stopped_review=nil H.stopped_result=nil H.stopped_list=nil H.stopped_mode="inspect" H.stopped_action="" H.stopped_note="" H.stopped_instruction="" H.stopped_check="" H.stopped_extra="" H.ack=nil
let row={attempt:{resourceId:"resource" engagementId:"engagement" dispatchId:"dispatch" agent:"Worker" projectId:"project" taskId:"task" fence:1 reason:"owned_runner_failure" inspectionAvailable:true sharedResourceAuthority:true} taskTitle:"Review output" taskStatus:"blocked" revision:"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" resolvable:true canContinue:true entryCount:1 entries:[{relativePath:"result.txt" kind:"file" bytes:12 sha256:"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}] nextEntry:nil}
let reviewed={reviewCommandId:"review" inspectionId:"inspection" expiresAt:9999999999999 inspection:row}
let inspect_command={service:"hagency.stopped.review" args:{commandId:"review" resourceId:"resource" engagementId:"engagement" dispatchId:"dispatch" expectedRevision:row.revision}}
let command={service:"hagency.stopped.resolve" args:{commandId:"resolve" resourceId:"resource" engagementId:"engagement" dispatchId:"dispatch" reviewCommandId:"review" reviewRevision:row.revision action:"keep_blocked" operatorNote:"Reviewed output and effects" continuationInstruction:nil}}
let result={commandId:"resolve" resourceId:"resource" engagementId:"engagement" dispatchId:"dispatch" action:"keep_blocked" taskId:"task" taskStatus:"blocked" replacementId:nil resolvedAt:12345}
let page={resourceId:"resource" dispatches:[row.attempt] nextAfter:nil}
// The interrupted-task list is now a section of Health & Recovery: open it as the app
// does, answer its alerts read, give the interrupted-task read the reply under test and
// answer the workspaces read. Only the calls made after it has loaded are then counted.
let hub=fn(reply){
    A.open_stopped_tasks("resource","","")
    assert(H.page=="health_hub" && H.calls[0].service=="hagency.alerts.list")
    H.host_callback({is_ok:true data:{resourceId:"resource" alerts:[] nextAfter:nil}})
    assert(H.calls[1].service=="hagency.stopped.list" && H.calls[1].args.resourceId=="resource" && H.calls[1].args.workspaceId=="")
    H.host_callback(reply)
    assert(H.calls[2].service=="hagency.workspaces.list")
    H.host_callback({is_ok:true data:{resourceId:"resource" workspaces:[] nextAfter:nil}})
    H.calls.clear()
}
'''
views={
 'loading':('H.busy=true','assert(!has(A.t("Couldn’t load this task’s record","暂时无法读取这个任务的检查记录"))) assert(button("stopped_refresh")==nil && button("stopped_review")==nil)'),
 'unavailable':('','assert(has(A.t("Couldn’t load this task’s record","暂时无法读取这个任务的检查记录"))) assert(!has(A.t("No files were recorded","没有文件记录"))) assert(button("stopped_review")==nil) button("stopped_refresh").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.stopped.get" && H.calls[0].args.dispatchId=="dispatch")'),
 'empty':('page.dispatches=[] hub({is_ok:true data:page})','assert(has(A.t("No interrupted tasks","没有中断的任务"))) assert(button("stopped_list_open")==nil)'),
 'list_unavailable':('hub({is_ok:false error:"management_busy"})','assert(has(A.t("Couldn’t load interrupted tasks","暂时无法读取中断的任务"))) assert(!has(A.t("No interrupted tasks","没有中断的任务"))) button("stopped_list_refresh").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.stopped.list" && H.calls[0].args.resourceId=="resource")'),
 'open':('hub({is_ok:true data:page})','button("stopped_list_open").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.stopped.get" && H.calls[0].args.dispatchId=="dispatch")'),
 'shared':('row.attempt.sharedResourceAuthority=false hub({is_ok:true data:page})','assert(!button("stopped_list_open").enabled) button("stopped_list_open").on_click() assert(H.calls.len()==0)'),
 'no_evidence':('row.attempt.inspectionAvailable=false hub({is_ok:true data:page})','assert(!button("stopped_list_open").enabled) button("stopped_list_open").on_click() assert(H.calls.len()==0)'),
 'inspect':('H.stopped_detail=row','assert(has("result.txt")) button("stopped_review").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.stopped.review" && H.calls[0].args.expectedRevision==row.revision)'),
 'historical':('H.stopped_detail=row row.resolvable=false row.canContinue=false','assert(button("stopped_review")==nil) A.review_stopped() assert(H.calls.len()==0)'),
 'files_next':('H.stopped_detail=row row.entryCount=9 row.nextEntry=8','button("stopped_inventory_next").on_click() assert(H.calls[0].args.entryOffset==8)'),
 'choose':('A.stopped_review_received(reviewed)','assert(button("stopped_commit")==nil) assert(button("stopped_choose_continue")!=nil) button("stopped_choose_blocked").on_click() assert(H.stopped_action=="keep_blocked" && H.calls.len()==0)'),
 'lost_settle_only':('row.canContinue=false A.stopped_review_received(reviewed)','assert(button("stopped_choose_continue")==nil) A.choose_stopped("continue") assert(H.stopped_action=="")'),
 'note_required':('A.stopped_review_received(reviewed) A.choose_stopped("accept_completed") H.stopped_note=""','button("stopped_confirm_review").on_click() assert(H.stopped_mode=="choose" && H.calls.len()==0)'),
 'continue_instruction_required':('A.stopped_review_received(reviewed) A.choose_stopped("continue") H.stopped_note="Reviewed effects" H.stopped_instruction=""','button("stopped_confirm_review").on_click() assert(H.stopped_mode=="choose" && H.calls.len()==0)'),
 'confirm':('A.stopped_review_received(reviewed) A.choose_stopped("keep_blocked") H.stopped_note="Reviewed effects" A.confirm_stopped()','assert(H.stopped_mode=="confirm") button("stopped_commit").on_click() assert(H.calls.len()==1 && H.calls[0].args.reviewCommandId=="review" && H.calls[0].args.reviewRevision==row.revision && H.calls[0].args.operatorNote=="Reviewed effects" && H.calls[0].args.action=="keep_blocked" && H.calls[0].args.continuationInstruction==nil)'),
 'continue':('A.stopped_review_received(reviewed) A.choose_stopped("continue") H.stopped_note="Reviewed effects" H.stopped_instruction="Finish remaining work" A.confirm_stopped()','button("stopped_commit").on_click() assert(H.calls[0].args.continuationInstruction=="Finish remaining work")'),
 'cancel':('A.stopped_review_received(reviewed) A.choose_stopped("keep_blocked") H.stopped_note="Reviewed effects" A.confirm_stopped()','button("stopped_cancel").on_click() assert(H.stopped_mode=="choose" && H.calls.len()==0)'),
 'pending':('A.stopped_review_received(reviewed) A.choose_stopped("keep_blocked") H.stopped_note="Reviewed effects" A.confirm_stopped() H.command=command','assert(!button("stopped_commit").enabled) button("stopped_commit").on_click() assert(H.calls.len()==0)'),
 'result':('A.stopped_result_received(result)','assert(has(A.t("Task Paused","任务已暂停"))) assert(button("stopped_commit")==nil && button("stopped_review")==nil) button("stopped_result_done").on_click() assert(H.page=="health_hub" && H.calls.len()==1 && H.calls[0].service=="hagency.alerts.list" && H.calls[0].args.resourceId=="resource")'),
}
callbacks={
 'detail':'A.open_stopped("resource","engagement","dispatch",0) H.callback(row) assert(H.stopped_detail.revision==row.revision)',
 'wrong_dispatch':'A.open_stopped("resource","engagement","dispatch",0) row.attempt.dispatchId="other" H.callback(row) assert(H.stopped_detail==nil && H.notice!="")',
 'malformed':'A.open_stopped("resource","engagement","dispatch",0) H.callback({}) assert(H.stopped_detail==nil && H.notice!="")',
 'late_page':'A.open_stopped("resource","engagement","dispatch",0) H.page="resources" H.callback(row) assert(H.stopped_detail==nil)',
 'late_offset':'A.open_stopped("resource","engagement","dispatch",0) H.stopped_offset=8 H.callback(row) assert(H.stopped_detail==nil)',
 'inconsistent':'A.open_stopped("resource","engagement","dispatch",0) row.resolvable=false H.callback(row) assert(H.stopped_detail==nil)',
 'wrong_list':'row.attempt.resourceId="foreign" hub({is_ok:true data:page}) assert(H.health.stopped.state=="error" && H.health.stopped.error=="management_invalid_result" && H.health.stopped.items.len()==0)',
 'stale_scope':'A.stopped_review_received(reviewed) A.choose_stopped("keep_blocked") H.stopped_note="Reviewed" A.confirm_stopped() H.stopped_dispatch="other" A.submit_stopped() assert(H.calls.len()==0)',
 'new_revision':'A.stopped_review_received(reviewed) H.stopped_detail=row.to_json().parse_json() H.stopped_detail.revision="changed" A.choose_stopped("accept_completed") assert(H.stopped_action=="")',
 'review_reply':'H.command=inspect_command A.retry_command() H.host_callback({is_ok:true data:reviewed}) assert(H.command==nil && H.stopped_mode=="choose" && H.ack=="review")',
 'wrong_review_reply':'H.command=inspect_command A.retry_command() reviewed.reviewCommandId="other" H.host_callback({is_ok:true data:reviewed}) assert(H.command!=nil && H.ack==nil)',
 'decision_reply':'H.command=command A.retry_command() H.host_callback({is_ok:true data:result}) assert(H.command==nil && H.stopped_mode=="result" && H.ack=="resolve")',
 'wrong_decision':'H.command=command A.retry_command() result.action="accept_completed" H.host_callback({is_ok:true data:result}) assert(H.command!=nil && H.ack==nil)',
 'lost_reply':'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_outcome_unknown"}) assert(H.command.args.commandId=="resolve" && H.ack==nil)',
 'lost_authority':'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_access_required"}) assert(H.command.args.commandId=="resolve" && H.ack==nil)',
 'expired':'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_stopped_review_expired"}) assert(H.command==nil && H.stopped_review==nil && H.ack=="resolve")',
 'conflict':'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_revision_conflict"}) assert(H.command==nil && H.stopped_detail==nil && H.ack=="resolve")',
 'save_failed':'A.save=fn(){return false} H.command=command A.retry_command() H.host_callback({is_ok:true data:result}) assert(H.stopped_mode=="result" && H.ack==nil)',
 'recover_review':'A.recover_native({operation:"review_stopped" commandId:"review" input:inspect_command.args}) H.callback({operation:"review_stopped" data:reviewed}) assert(H.stopped_mode=="choose" && H.ack=="review")',
 'recover_decision':'A.recover_native({operation:"resolve_stopped" commandId:"resolve" input:command.args}) H.callback({operation:"resolve_stopped" data:result}) assert(H.stopped_mode=="result" && H.ack=="resolve")',
 'wrong_recovery':'A.recover_native({operation:"resolve_stopped" commandId:"resolve" input:command.args}) result.dispatchId="other" H.callback({operation:"resolve_stopped" data:result}) assert(H.ack==nil && H.notice!="")',
}
records=[]
for lang,language in [('en','en'),('zh','zh-CN')]:
 cases={name:state+'\nlet root=View{'+pages+hub+'}\ncollect(root)\n'+check for name,(state,check) in views.items()};cases.update(callbacks)
 for name,check in cases.items():
  script=a.output/(name+'-'+lang+'.splash');script.write_text(bundle_fixture(source+SETUP+fixture+check+'\n',language)+'true\n')
  r=subprocess.run([str(a.vm.resolve()),'eval',str(script)],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT);script.with_suffix('.log').write_text(r.stdout);records.append({'case':name+'-'+lang,'passed':r.returncode==0})
(a.output/'report.json').write_text(json.dumps(records,indent=2)+'\n');print(json.dumps({'passed':sum(x['passed'] for x in records),'total':len(records),'failed':[x['case'] for x in records if not x['passed']]}));raise SystemExit(not all(x['passed'] for x in records))
