#!/usr/bin/env python3
"""Check actual resource-detail and navigation subtrees in the pinned script VM.

These are script-object/route checks, not native screenshots or budget authority.
The whole shipped bundle is evaluated; the pool page, its page bar, the advanced
settings page and the bottom navigation are rendered from their real subtrees.
"""
import argparse
import json
from pathlib import Path
import subprocess
from check_full_bundle import APP, fixture

SETUP = '''
let H=mod.hagency let A=mod.resource_detail_actions let host=mod.resource_detail_host
// Names the shared fixture does not stub, used by the tab bar.
let RowAlign={Center:0} base.draw_icon_end={}
A.redraw=fn(){} A.save=fn(){return true} A.pool_info_load=fn(id){}
H.ready=true H.entry_role="owner" H.entry_choosing=false H.page="resource_detail" H.resource_id="resource_1"
H.busy=false H.reading=false H.command=nil H.notice="" H.capability="coding" H.resource_detail=nil
let calls=[]
host.request=fn(service,args,done){calls.push({service:service args:args done:done})}
let texts=[] let found={}
let collect=fn(value){
    if !value.is_object() {return}
    let {text=""}=value
    if text != "" {texts.push(text)}
    for i key child in value {let k=key.to_string() if k!="" && k!="0" && child.is_object() {found[k]=child} collect(child)}
}
let has=fn(text){for value in texts {if value == text {return true}} return false}
let widget=fn(id){let out=nil for key value in found {if key == id {out=value}} return out}
let render=fn(){texts=[] found={} collect(View{@@SECTION@@}) collect(View{@@BAR@@})}
'''
OBSERVED = '''H.resource_detail={protocol:"hagency-management-v1" observedAtMs:1000 choices:[] editing:{allowed:false reason:"contribution_history_not_proven"} resource:{id:"resource_1" framework:"codex" model:"Model with a long descriptive name" reasoning:"high" capabilities:["coding","documentation"] published:false budget:{remainingTokens:nil pool:{ceiling:5000 period:"monthly" committed:300}} usage:{spent:nil spend_period_key:nil}}}'''
# Each case: state, then checks against the rendered pool page and its page bar.
SCENARIOS = {
    # Reading: placeholders only; no failure row and no retry yet.
    'loading': ('H.busy=true H.reading=true', 'assert(widget("resource_retry")==nil && !has(A.t("Couldn’t load this pool","暂时无法读取此资源池")))'),
    'unavailable': ('', '''assert(has(A.t("Couldn’t load this pool","暂时无法读取此资源池")) && widget("resource_retry")!=nil)
widget("resource_retry").on_click() assert(calls.len()==1 && calls[0].service=="hagency.resources.get" && calls[0].args.id=="resource_1")
calls=[] H.busy=false H.reading=false'''),
    # Nothing measured: the remainder is unknown, never a number, and used has no figure.
    'unmeasured': (OBSERVED, '''assert(has(A.t("Unknown","未知")) && has(A.t("left","剩余")) && widget("pool_legend_left").text==A.t("Left ","剩余 ")+A.t("Unknown","未知")+A.t(" of ","，共 ")+A.tokens(5000))
assert(widget("pool_legend_used").text==A.t("Used ","已用 ")+A.t("—","—"))'''),
    'measured': (OBSERVED+'\nH.resource_detail.resource.budget.remainingTokens=4700\nH.resource_detail.resource.usage.spent=120\nH.resource_detail.resource.usage.spend_period_key="2026-10"\nH.resource_detail.resource.published=true',
        '''assert(widget("pool_legend_used").text==A.t("Used ","已用 ")+A.tokens(120))
assert(widget("pool_legend_left").text==A.t("Left ","剩余 ")+A.token_summary(4700)+A.t(" of ","，共 ")+A.tokens(5000))
assert(has(A.token_summary(4700)) && !has(A.t("Unknown","未知")))
H.page="pool_advanced" H.pool_sub_rid="resource_1" texts=[] found={}
let advanced=@@ADVANCED@@ collect(advanced)
assert(has(A.t("Shown · the model and monthly maximum are locked","公开中 · 模型和每月上限已锁定")) && widget("resource_publish_switch").draw_bg.selected==1.0)
H.page="resource_detail" render()'''),
    # A zero maximum is a real amount, not "not set".
    'zero': (OBSERVED+'\nH.resource_detail.resource.budget.pool.ceiling=0\nH.resource_detail.resource.budget.remainingTokens=0',
        'assert(has(A.tokens(0)) && widget("pool_max_value").text==A.tokens(0) && !has(A.t("No maximum yet","未设置每月上限")))'),
    'unknown_limit': (OBSERVED+'\nH.resource_detail.resource.budget.pool.ceiling=nil\nH.resource_detail.resource.budget.pool.period=nil',
        'assert(has(A.t("No maximum yet","未设置每月上限")) && widget("pool_max_value").text==A.t("Not set","未设置") && widget("pool_legend_left")==nil)'),
}
# Shared by every case with a snapshot: editing is unavailable, so the model row is locked
# and cannot open the editor; reasoning shows its label.
DETAIL_CHECKS = '''assert(has(A.pool_model_text(H.resource_detail.resource)+" · "+A.t("locked","已锁定")))
assert(widget("owner_pool_config").enabled==false)
assert(has("Model with a long descriptive name · "+A.t("reasoning ","推理 ")+A.t("High","高")+" · "+A.capability_label("coding")+A.t(", ","、")+A.capability_label("documentation")+" · "+A.t("locked","已锁定")))
assert(A.pool_view(H.resource_detail).row.id=="resource_1")
'''
TAIL = '''// Back sits in the page bar; it is usable unless a write holds the app.
let back=widget("resource_back")
assert(back!=nil && back.enabled==A.nav_free())
if back.enabled {back.on_click() assert(H.page == "resources")}
assert(H.capability == "coding")
H.busy=false H.reading=false
A.open_resource("resource_2")
assert(H.page == "resource_detail" && H.resource_id == "resource_2")
assert(H.resource_detail == nil)
let last=calls[calls.len()-1]
assert(last.service == "hagency.resources.get" && last.args.id == "resource_2")
last.done({is_ok:true data:{protocol:"hagency-management-v1" resource:{id:"wrong"}}})
assert(H.resource_detail == nil && H.notice != "")
H.busy=false
A.open_resource("resource_2")
last=calls[calls.len()-1]
last.done({is_ok:true data:{protocol:"hagency-management-v1" choices:[] resource:{id:"resource_2" framework:"codex" model:"m"}}})
assert(H.resource_detail.resource.id == "resource_2")
// The pool page replaces the tab bar with its own bar; nothing navigates while the app is busy.
H.busy=true
let nav=View{@@NAV@@}
assert(nav.len() == 0)
A.navigate("overview")
assert(H.page == "resource_detail")
// On a tab page the owner's tabs show, and the manager-only Pools tab stays hidden.
H.busy=false H.page="resources"
nav=View{@@NAV@@}
texts=[] found={} collect(nav)
assert(widget("nav_resources").visible && widget("nav_accounts").visible && !widget("nav_projects").visible && !widget("nav_agents").visible)
true
'''


def page(source, anchor):
    """One page's subtree: from its anchor to the next page, without the next page's comments."""
    start = source.index(anchor)
    lines = source[start:source.index('\n        if H.page==', start)].split('\n')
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
    section = page(source, '        if H.page == "resource_detail" {View{')
    advanced = 'View{'+page(source, '        if H.page=="pool_advanced" {View{')+'}'
    bar = source[source.index('    page_bar := View{'):source.index('    notice := mod.widgets.HagencyHint{')]
    bar = bar[bar.index('on_render:||{')+len('on_render:||{'):].rsplit('}}', 1)[0]
    nav = source[source.index('    navigation := View{'):source.index('    page_bar := View{')]
    nav = nav[nav.index('on_render:||{')+len('on_render:||{'):].rsplit('}}', 1)[0]
    setup = SETUP.replace('@@SECTION@@', section).replace('@@BAR@@', bar)
    results = []
    for language in ['en', 'zh-CN']:
        prefix = fixture(source+'\nmod.resource_detail_actions=A\nmod.resource_detail_host=host\n', language)
        for case, (state, checks) in SCENARIOS.items():
            script = prefix+setup+state+'\nrender()\n'+checks.replace('@@ADVANCED@@', advanced)+'\n'
            if case not in ['loading', 'unavailable']:
                script += DETAIL_CHECKS
            script += TAIL.replace('@@NAV@@', nav)
            path = args.output/f'{case}-{language}.splash'
            path.write_text(script)
            run = subprocess.run([str(args.vm.resolve()), 'eval', str(path)], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            path.with_suffix('.log').write_text(run.stdout)
            results.append({'case': f'{case}-{language}', 'passed': run.returncode == 0})
    (args.output/'results.json').write_text(json.dumps(results, indent=2)+'\n')
    print(json.dumps({'passed': sum(r['passed'] for r in results), 'total': len(results), 'failed': [r['case'] for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))


if __name__ == '__main__':
    main()
