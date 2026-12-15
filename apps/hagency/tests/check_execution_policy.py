#!/usr/bin/env python3
"""Exercise shipped permission pages and original-command recovery in the VM.

Widgets are inert objects. This does not replace native window acceptance.
The whole shipped bundle is evaluated; the Tools & Permissions hub (its Agents
tab lists execution policies), the Agent permission page and the confirmation
alert that now carries the review step are rendered from their real subtrees.
"""
import argparse
import json
import subprocess
from pathlib import Path
from check_full_bundle import APP, fixture

p = argparse.ArgumentParser()
p.add_argument('vm', type=Path)
p.add_argument('--output', type=Path, required=True)
a = p.parse_args()
a.output.mkdir(parents=True, exist_ok=False)
source = (APP / 'bundle/main.splash').read_text()


def subtree(anchor, end):
    start = source.index(anchor)
    lines = source[start:source.index(end, start)].split('\n')
    while lines[-1].strip() == '' or lines[-1].strip().startswith('//'):
        lines.pop()
    return '\n'.join(lines)


hub = subtree('        if A.tools_hub_page() {View{', '\n        if H.page==')
policy = subtree('        if H.page=="execution_policy" {View{', '\n        if H.page==')
# The review step is the confirmation alert drawn by the alert layer.
alert = 'View{let kind=A.alert_kind()\n' + subtree('        if kind=="policy_change" {View{', '\n        if kind==') + '\n}'
pages = hub + '\n' + policy + '\n' + alert
fixture_state = '''
let H=mod.hagency let A=mod.policy_actions let host=mod.policy_host
A.redraw=fn(){} A.save=fn(){return true}
H.calls=[] H.callback=nil H.host_callback=nil H.ack=nil
// Transport fixtures: reads hand the raw reply to H.callback; commands go through host.request.
A.request=fn(service,args,done){H.calls.push({service:service args:args}) H.callback=done}
A.acknowledge=fn(id){H.ack=id}
A.submit=fn(service,args){H.calls.push({service:service args:args})}
host.request=fn(service,args,done){H.calls.push({service:service args:args}) H.host_callback=done}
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
H.ready=true H.entry_role="owner" H.busy=false H.command=nil H.notice=""
H.page="execution_policy" H.policy_resource="resource" H.policy_engagement="engagement" H.policy_after="" H.policy_list=nil H.policy_detail=nil H.policy_draft=nil H.policy_mode="detail" H.ack=nil H.needs_signin=false
A.open_resource=fn(id){H.page="resource_detail" H.resource_id=id}
let row={resourceId:"resource" engagementId:"engagement" agent:"Writer" projectId:"project" projectName:"Project Alpha" framework:"codex" executionPolicy:{yolo:false} appliesTo:"next_dispatch" revision:"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
let page={resourceId:"resource" agents:[row] nextAfter:nil}
let result=row.to_json().parse_json()
result.executionPolicy.yolo=true result.revision="bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
let command={service:"hagency.execution_policy.edit" args:{commandId:"original" resourceId:"resource" engagementId:"engagement" expectedRevision:row.revision executionPolicy:{yolo:true}}}
'''
views = {
    # Chat-only to standard is a real change even though yolo stays false; the alert's save sends it.
    'shared_chat_to_standard': ('row.sharedMode="chat" H.policy_detail=row A.choose_policy(false)', 'assert(button("policy_save").enabled) button("policy_save").on_click() assert(H.calls.len()==1 && !H.calls[0].args.executionPolicy.yolo)'),
    # Shared Agents open the hub's pending requests, which also reads shared approval requests.
    'shared_pending_requests': ('row.sharedMode="standard" H.policy_detail=row', 'button("policy_grants").on_click() assert(H.page=="tool_approvals" && H.calls[0].service=="hagency.shared_approvals.list" && H.calls[1].service=="hagency.tool_approvals.list" && H.calls[1].args.resourceId=="resource")'),
    'saved_permissions': ('H.policy_detail=row', 'button("policy_grants").on_click() assert(H.page=="tool_grants" && H.calls.len()==1 && H.calls[0].service=="hagency.tool_grants.list" && H.calls[0].args.resourceId=="resource" && H.calls[0].args.engagementId=="engagement" && H.calls[0].args.after=="")'),
    'saved_permissions_pending': ('H.policy_detail=row H.command=command', 'assert(!button("policy_grants").enabled) button("policy_grants").on_click() assert(H.calls.len()==0 && H.command.args.commandId=="original")'),
    'saved_permissions_draft': ('H.policy_detail=row A.choose_policy(true)', 'assert(!button("policy_grants").enabled) A.open_policy_grants() assert(H.calls.len()==0 && H.policy_mode=="edit" && H.policy_draft.executionPolicy.yolo)'),
    'saved_permissions_result': ('A.policy_received(result)', 'button("policy_grants").on_click() assert(H.page=="tool_grants" && H.calls[0].args.engagementId=="engagement")'),
    # Reading: placeholders only, no failure row, no retry and no choices.
    'loading': ('H.busy=true', 'assert(!has(A.t("Couldn’t load this Agent’s permissions","暂时无法读取此 Agent 的权限"))) assert(button("policy_refresh")==nil && button("policy_unrestricted")==nil && button("policy_save")==nil)'),
    'unavailable': ('', 'assert(has(A.t("Couldn’t load this Agent’s permissions","暂时无法读取此 Agent 的权限"))) assert(button("policy_save")==nil && button("policy_unrestricted")==nil) button("policy_refresh").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.execution_policy.get" && H.calls[0].args.engagementId=="engagement")'),
    'list_empty': ('H.page="execution_policies" H.policy_list=page page.agents=[]', 'assert(has(A.t("No Agents yet","还没有 Agent")))'),
    'list_unavailable': ('H.page="execution_policies"', 'assert(has(A.t("Couldn’t load Agents","暂时无法读取 Agent 列表"))) assert(!has(A.t("No Agents yet","还没有 Agent")))'),
    'list_agent': ('H.page="execution_policies" H.policy_list=page', 'assert(has("Writer") && has(A.t("In project chat ","所在项目（聊天）：")+"Project Alpha")) button("policy_list_open").on_click() assert(H.calls.len()==1 && H.calls[0].service=="hagency.execution_policy.get" && H.calls[0].args.engagementId=="engagement")'),
    'list_next': ('H.page="execution_policies" H.policy_list=page page.nextAfter="cursor"', 'button("policy_list_next").on_click() assert(H.calls[0].args.after=="cursor" && H.calls[0].args.resourceId=="resource")'),
    'list_first': ('H.page="execution_policies" H.policy_list=page H.policy_after="cursor"', 'button("policy_list_first").on_click() assert(H.calls[0].args.after=="")'),
    'detail': ('H.policy_detail=row', 'assert(has("Writer") && has(A.t("In project chat ","所在项目（聊天）：")+"Project Alpha")) assert(button("policy_save")==nil) button("policy_unrestricted").on_click() assert(H.policy_mode=="edit" && H.policy_draft.executionPolicy.yolo && H.calls.len()==0)'),
    # Claude now has full trust; a runtime without it (Octos outside a shared pool) still refuses.
    'unsupported': ('H.policy_detail=row row.framework="octos"', 'assert(!button("policy_unrestricted").enabled) A.choose_policy(true) assert(H.policy_draft==nil)'),
    'unchanged': ('H.policy_detail=row A.choose_policy(false)', 'assert(!button("policy_standard").enabled) button("policy_save").on_click() assert(H.policy_mode=="edit" && H.calls.len()==0)'),
    'cancel': ('H.policy_detail=row A.choose_policy(true)', 'button("policy_cancel").on_click() assert(H.policy_draft==nil && H.policy_mode=="detail" && H.calls.len()==0)'),
    'review': ('H.policy_detail=row A.choose_policy(true) A.review_policy()', 'assert(has(A.t("Fully Trust “Writer”?","要完全信任「Writer」吗？"))) assert(has(A.t("Standard permissions","标准权限")) && has(A.policy_choice_label(row,true))) button("policy_save").on_click() assert(H.calls.len()==1 && H.calls[0].service==command.service && H.calls[0].args.expectedRevision==row.revision && H.calls[0].args.executionPolicy.yolo)'),
    # The review is the alert; leaving it sends nothing and drops the unsent choice.
    'review_back': ('H.policy_detail=row A.choose_policy(true) A.review_policy()', 'button("policy_cancel").on_click() assert(H.policy_mode=="detail" && H.policy_draft==nil && H.calls.len()==0)'),
    'pending': ('H.policy_detail=row A.choose_policy(true) A.review_policy() H.command=command', 'assert(button("policy_save")==nil) A.submit_policy() assert(H.calls.len()==0)'),
    'result': ('A.policy_received(result)', 'assert(has(A.t("Saved · applies to the next task","已保存 · 下一个任务生效"))) assert(button("policy_save")==nil) A.refresh_page() assert(H.calls[0].service=="hagency.execution_policy.get" && H.policy_detail==nil && H.policy_mode=="detail")'),
}
callbacks = {
    'valid_detail': 'A.open_policy("resource","engagement") H.callback(row) assert(H.policy_detail.agent=="Writer")',
    'wrong_resource': 'A.open_policy("resource","engagement") row.resourceId="other" H.callback(row) assert(H.policy_detail==nil && H.notice!="")',
    'wrong_agent': 'A.open_policy("resource","engagement") row.engagementId="other" H.callback(row) assert(H.policy_detail==nil && H.notice!="")',
    'malformed': 'A.open_policy("resource","engagement") H.callback({resourceId:"resource"}) assert(H.policy_detail==nil && H.notice!="")',
    'nonboolean': 'A.open_policy("resource","engagement") row.executionPolicy.yolo="true" H.callback(row) assert(H.policy_detail==nil && H.notice!="")',
    'wrong_application': 'A.open_policy("resource","engagement") row.appliesTo="current_dispatch" H.callback(row) assert(H.policy_detail==nil && H.notice!="")',
    'late_page': 'A.open_policy("resource","engagement") H.page="overview" H.callback(row) assert(H.policy_detail==nil)',
    'late_agent': 'A.open_policy("resource","engagement") H.policy_engagement="other" H.callback(row) assert(H.policy_detail==nil)',
    'list_scope': 'A.open_policies("resource","") row.resourceId="other" H.callback(page) assert(H.policy_list==nil && H.notice!="")',
    'list_malformed': 'A.open_policies("resource","") page.agents=[nil] H.callback(page) assert(H.policy_list==nil && H.notice!="")',
    'list_late_page': 'A.open_policies("resource","") H.policy_after="other" H.callback(page) assert(H.policy_list==nil)',
    'stale_review': 'H.policy_detail=row A.choose_policy(true) A.review_policy() row.revision="changed" A.submit_policy() assert(H.calls.len()==0)',
    'scope_changed': 'H.policy_detail=row A.choose_policy(true) A.review_policy() H.policy_resource="other" A.submit_policy() assert(H.calls.len()==0)',
    'lost_reply': 'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_outcome_unknown"}) assert(H.command.args.commandId=="original" && H.ack==nil)',
    'authority_loss': 'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_access_required"}) assert(H.command.args.commandId=="original" && H.ack==nil)',
    'conflict': 'H.command=command A.retry_command() H.host_callback({is_ok:false error:"management_revision_conflict"}) assert(H.command==nil && H.policy_detail==nil && H.ack=="original")',
    'success': 'H.command=command A.retry_command() H.host_callback({is_ok:true data:result}) assert(H.command==nil && H.policy_mode=="result" && H.policy_detail.executionPolicy.yolo && H.ack=="original")',
    'wrong_success': 'H.command=command A.retry_command() result.executionPolicy.yolo=false H.host_callback({is_ok:true data:result}) assert(H.command.args.commandId=="original" && H.ack==nil)',
    'save_failed': 'A.save=fn(){return false} H.command=command A.retry_command() H.host_callback({is_ok:true data:result}) assert(H.policy_mode=="result" && H.ack==nil)',
    'restart': 'A.recover_native({operation:"edit_execution_policy" commandId:"original" input:command.args}) H.callback({operation:"edit_execution_policy" data:result}) assert(H.policy_mode=="result" && H.ack=="original" && H.calls.len()==1)',
    'wrong_restart': 'H.command=command A.recover_native({operation:"edit_execution_policy" commandId:"original" input:command.args}) result.engagementId="other" H.callback({operation:"edit_execution_policy" data:result}) assert(H.command.args.commandId=="original" && H.ack==nil)',
}
records = []
for lang in ['en', 'zh']:
    base = fixture(source + '\nmod.policy_actions=A\nmod.policy_host=host\n', 'zh-CN' if lang == 'zh' else 'en') + fixture_state
    cases = {name: state + '\nlet root=View{' + pages + '}\ncollect(root)\n' + check for name, (state, check) in views.items()}
    cases.update(callbacks)
    for name, check in cases.items():
        script = a.output / (name + '-' + lang + '.splash')
        script.write_text(base + check + '\ntrue\n')
        r = subprocess.run([str(a.vm.resolve()), 'eval', str(script)], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        script.with_suffix('.log').write_text(r.stdout)
        records.append({'case': name + '-' + lang, 'passed': r.returncode == 0})
(a.output / 'report.json').write_text(json.dumps(records, indent=2) + '\n')
print(json.dumps({'passed': sum(x['passed'] for x in records), 'total': len(records), 'failed': [x['case'] for x in records if not x['passed']]}))
raise SystemExit(not all(x['passed'] for x in records))
