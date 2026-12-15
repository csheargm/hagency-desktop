#!/usr/bin/env python3
"""Evaluate actual resource cards and exact-ID callbacks, not native pixels.

The whole shipped bundle is evaluated (check_full_bundle.fixture) and these checks run
in its scope. The Resource Pools list and the pool page are rendered from their real
subtrees; only drawing, saving, the host transport and the navigation targets whose
exact argument is under test (A.open_resource, A.resource_connection, A.more) are
replaced, so each tap records the ID it would open.
"""
import argparse
import json
from pathlib import Path
import subprocess
from check_full_bundle import APP, fixture

SETUP = '''
// Widget-prelude names the shared fixture does not stub.
let Ellipsis=0
let ui={content:{scroll_to:fn(name){} reset_scroll:fn(){}}}
H.calls=[]
host.request=fn(service,args,done){H.calls.push({service:service args:args})}
A.redraw=fn(){} A.save=fn(){return true} A.pool_info_load=fn(id){}
A.open_resource=fn(id){H.opened=id}
A.resource_connection=fn(row){H.connected=row.id}
A.more=fn(){H.more=true}
H.ready=true H.entry_role="owner" H.entry_choosing=false H.page="resources" H.busy=false H.reading=false H.notice=""
H.session={account:"@owner:test" device:"device" features:[]}
H.resources=[] H.resource_after=nil H.connections=[] H.capability="coding" H.command={id:"original"}
H.owner.poolsReady=true H.owner.accountId="" H.pool_meta=nil
let texts=[]
let found=[]
let collect=fn(value){
    if !value.is_object(){return}
    let {text=""}=value
    if text != "" {texts.push(text)}
    for i key child in value {
        let k=key.to_string()
        if k!="" && k!="0" && child.is_object() {found.push({id:k widget:child})}
        collect(child)
    }
}
let has=fn(text){for value in texts {if value == text {return true}} return false}
// Some shown text contains this part.
let has_part=fn(part){for value in texts {if value.split(part).len()>1 {return true}} return false}
let all=fn(id){let out=[] for f in found {if f.id==id {out.push(f.widget)}} return out}
let find=fn(id){let list=all(id) return if list.len()==0 {nil} else {list[0]}}
let render_list=fn(){texts=[] found=[] H.page="resources" collect(View{@@LIST@@})}
// The pool page for one row: its connection entry replaces the list's old "offer" button.
let render_detail=fn(row){
    texts=[] found=[]
    H.page="resource_detail" H.resource_id=row.id
    H.resource_detail={protocol:"hagency-management-v1" observedAtMs:1000 choices:[] editing:{allowed:false reason:"contribution_history_not_proven"} resource:row}
    collect(View{@@DETAIL@@})
}
let resource=fn(id){return {id:id model:"Same model" framework:"codex" capabilities:["coding","documentation"] budget:{remainingTokens:123456 reserved:0 pool:{ceiling:123456 period:"monthly"}} usage:{spent:nil}}}
'''
CASES = {
    'empty': ('', '''assert(has(A.t("No resource pools yet","还没有资源池")))
assert(find("create")!=nil && all("resource_detail").len()==0)'''),
    # Two pools with the same model and no local name: each row must still say which
    # resource it is (its shortened ID), so the owner can tell them apart.
    'same_model_budget': ('H.resources=[resource("res_aaaaaaaaaaaa11111111"),resource("res_bbbbbbbbbbbb22222222")]', '''assert(all("resource_detail").len()==2)
assert(has_part("res_…11111111"))
assert(has_part("res_…22222222"))
assert(has(A.t("","剩余 ")+A.token_summary(123456)+A.t(" left · "," · 每月 ")+A.tokens(123456)+A.t(" a month","")))'''),
    # When the shortened IDs collide, the full IDs are shown instead.
    'abbreviation_collision': ('H.resources=[resource("res_aaaaaaaaaaaaxxxxxxxx"),resource("res_bbbbbbbbbbbbxxxxxxxx")]', '''assert(has_part(H.resources[0].id))
assert(has_part(H.resources[1].id))
assert(!has_part("res_…xxxxxxxx"))'''),
    # A zero maximum is a real zero; an unknown one is never shown as a number.
    'zero_and_unknown': ('H.resources=[resource("short-id"),resource("other-id")] H.resources[0].budget.remainingTokens=0 H.resources[0].budget.pool.ceiling=0 H.resources[1].budget.remainingTokens=nil H.resources[1].budget.pool.ceiling=nil H.resources[1].budget.pool.period=nil', '''assert(has(A.t("","剩余 ")+A.token_summary(0)+A.t(" left · "," · 每月 ")+A.tokens(0)+A.t(" a month","")))
assert(has(A.t("No monthly maximum yet","尚未设置每月上限")))'''),
    # While the app is busy nothing on the list or the pool page can be started.
    'busy_paging': ('H.busy=true H.resources=[resource("res_aaaaaaaaaaaa11111111")] H.resource_after="cursor"', '''assert(find("pool_search_go").enabled == false)
assert(find("pool_list_tip_open").enabled == false)
assert(find("owner_pool_create").enabled == false)
assert(find("owner_device_shortcut").enabled == false)
assert(find("more").enabled == false)
assert(find("resource_detail").enabled == false)
assert(find("pool_device_open").enabled == false)
render_detail(H.resources[0])
assert(find("resource_connections").enabled == false)'''),
    # A connection's server-side label is not shown as the resource's name; its
    # connection is reached from the pool page.
    'named_connection': ('H.resources=[resource("resource-with-connection")] H.connections=[{resourceId:"resource-with-connection" ownerMxid:"@owner:test" executorDeviceId:"device" label:"Server label is separate"}]', '''assert(!has("Server label is separate"))
render_detail(H.resources[0])
assert(find("resource_connections")!=nil)
assert(!has("Server label is separate"))'''),
    'unicode_shortening': ('H.resources=[resource("资源资源一二三四五六七八九十甲乙丙丁戊己庚辛壬癸")]', '''assert(A.resource_short_id(H.resources[0].id) == "资源资源…丙丁戊己庚辛壬癸")'''),
}
# Every row opens exactly its own resource, and its pool page connects exactly that one.
TAIL = '''if !H.busy {
    let rows=H.resources
    for i row in rows {
        H.busy=false
        render_list()
        all("resource_detail")[i].on_click()
        assert(H.opened == row.id)
        render_detail(row)
        find("resource_connections").on_click()
        assert(H.connected == row.id)
    }
}
assert(H.capability == "coding")
assert(H.command.id == "original")
'''


def page(source, anchor):
    """One page's subtree: from its anchor to the next page, without the next page's comments."""
    start = source.index(anchor)
    lines = source[start:source.index('\n        if H.page', start)].split('\n')
    while lines[-1].strip() == '' or lines[-1].strip().startswith('//'):
        lines.pop()
    return '\n'.join(lines)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('vm', type=Path)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    source = (APP/'bundle/main.splash').read_text()
    setup = SETUP.replace('@@LIST@@', page(source, '        if H.page == "resources" {View{')).replace('@@DETAIL@@', page(source, '        if H.page == "resource_detail" {View{'))
    results = []
    for language, code in [('en', 'en'), ('zh', 'zh-CN')]:
        for case, (state, assertions) in CASES.items():
            script = setup+state+'\nrender_list()\n'+assertions+'\n'+TAIL
            path = args.output/f'{case}-{language}.splash'
            path.write_text(fixture(source+script, code)+'true\n')
            run = subprocess.run([str(args.vm.resolve()), 'eval', str(path)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            (args.output/f'{case}-{language}.log').write_text(run.stdout)
            results.append({'case': f'{case}-{language}', 'passed': run.returncode == 0})
    (args.output/'results.json').write_text(json.dumps(results, indent=2)+'\n')
    print(json.dumps({'passed': sum(r['passed'] for r in results), 'total': len(results), 'failed': [r['case'] for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))


if __name__ == '__main__':
    main()
