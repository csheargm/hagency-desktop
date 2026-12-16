#!/usr/bin/env python3
"""Every alert's actions sit inside one rounded card (#63).

The shared alert buttons draw a flat face of their own (no inherited grey
gradient, bevel or material), and the buttons in the card's bottom corners round
them. Every alert kind's source is checked; several are drawn in the pinned
Splash VM, in EN/CN and light/dark. Pixels need a native verifier.
"""
import argparse,json,re,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture

BUTTON=re.compile(r'(\w+) := mod\.widgets\.HagencyAlert(?:Button|Bold|Danger)\{(draw_bg \+: \{[^}]*\} )?')

def corners(match):
    props=match[2] or ''
    return ('border_radius_bl:7.0' in props,'border_radius_br:7.0' in props)

def static_checks(source):
    """Each kind: a two-button row rounds its outer bottom corners; a stacked list rounds its last button."""
    start=source.index('    if kind!="" {alert_scrim := mod.widgets.HagencyScrim{mod.widgets.HagencyAlert{')
    block=source[start:source.index('\n    }}}\n',start)]
    kinds=re.split(r'\n        if kind',block)[1:]
    assert len(kinds)==15,len(kinds)
    problems=[]
    for body in kinds:
        name=body.split('{',1)[0].strip()
        rows=[r for r in re.split(r'\n\s*(?:if [^\n{]*\{)?View\{width:Fill height:44 flow:Right',body)[1:]]
        for row in rows:
            left,right=row.split('mod.widgets.HagencyVDivider{}',1)
            right=right.split('\n            }',1)[0]
            for m in BUTTON.finditer(left):
                if corners(m)!=(True,False):problems.append((name,m[1],'left'))
            for m in BUTTON.finditer(right):
                if corners(m)!=(False,True):problems.append((name,m[1],'right'))
        last=list(BUTTON.finditer(body))[-1]
        if not any(corners(last)):problems.append((name,last[1],'no bottom corner'))
        if not rows:
            buttons=list(BUTTON.finditer(body))
            if corners(buttons[-1])!=(True,True):problems.append((name,buttons[-1][1],'stack end'))
            for m in buttons[:-1]:
                if any(corners(m)) and m[1]!=buttons[-1][1]:problems.append((name,m[1],'stack middle'))
    assert not problems,problems
    styles=source[source.index('mod.widgets.HagencyAlert ='):source.index('mod.widgets.HagencySkeleton =')]
    face=styles[styles.index('pixel:fn()'):styles.index('mod.widgets.HagencyAlertBold')]
    assert 'sdf.box_all(' in face and 'sdf.stroke' not in face
    assert 'color_2:' not in styles and 'color_2_' not in styles
    assert 'self.color.mix(self.color_focus,self.focus).mix(self.color_hover,self.hover).mix(self.color_down,self.down).mix(self.color_disabled,self.disabled)' in face
    return block

SETUP='''
let H=mod.hagency let A=mod.alert_card_actions
A.redraw=fn(){return nil}
let find=fn(value,id){
    if !value.is_object(){return nil}
    for i key child in value {
        if key.to_string()==id {return child}
        let found=find(child,id)
        if found!=nil {return found}
    }
    return nil
}
let corner=fn(card,id,bl,br){
    let b=find(card,id)
    assert(b!=nil)
    assert(b.draw_bg.border_radius_bl==bl && b.draw_bg.border_radius_br==br)
    assert(b.draw_bg.color==#0000 && b.draw_bg.color_focus==mod.widgets.RINX_SELECTED && b.draw_bg.color_disabled==#0000)
    assert(b.draw_bg.color_hover==mod.widgets.RINX_HOVER && b.draw_bg.color_down==mod.widgets.RINX_PRESSED)
    return b
}
assert(mod.widgets.HagencyAlert.spacing==0 && mod.widgets.HagencyAlert.padding==0 && mod.widgets.HagencyAlert.draw_bg.border_radius==7.0)
H.local_pending="" H.local_discard="" H.local_after="" H.local_confirm="" H.local_failure="hagency.personal_agents.policy" H.local_kept=nil H.local_failure_reason="x" H.local_failure_code=""
H.personal_detail=nil H.personal_id="l1" H.busy=false H.command=nil
H.resource_detail={resource:{published:false}} H.web.publicationReview=true
let draw=fn(kind){return mod.widgets.HagencyAlert{@@CARD@@}}
'''
CASES='''
let k=nil
for kind in ["policy","model"] {k=draw(kind)
    corner(k,"local_discard_confirm",0.0,0.0)
    let keep=corner(k,"local_discard_keep",7.0,7.0)
    assert(find(k,"local_discard_confirm").draw_text.color==mod.widgets.RINX_DANGER_FG && find(k,"local_discard_confirm").draw_text.color_focus==mod.widgets.RINX_DANGER_FG)
    H.local_discard=kind H.local_after="pending" keep.on_click() assert(H.local_discard=="" && H.local_after=="")
}
k=draw("pool") corner(k,"local_discard_keep",7.0,0.0) corner(k,"local_discard_confirm",0.0,7.0)
k=draw("encrypt") corner(k,"local_encrypt_cancel",7.0,0.0) corner(k,"local_encrypt_confirm",0.0,7.0)
k=draw("failure") corner(k,"local_failure_ok",7.0,7.0)
H.local_kept={} k=draw("failure") corner(k,"local_failure_discard",7.0,0.0) corner(k,"local_failure_recheck",0.0,7.0) H.local_kept=nil
k=draw("retire") corner(k,"local_retire_confirm",0.0,0.0) corner(k,"local_retire_cancel",7.0,7.0)
for listed in [false,true] {H.resource_detail.resource.published=listed k=draw("resource_publish")
    corner(k,"resource_publish_cancel",7.0,0.0) corner(k,"resource_publish_confirm",0.0,7.0)}
'''

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    source=(APP/'bundle/main.splash').read_text()
    block=static_checks(source)
    card=block[block.index('mod.widgets.HagencyAlert{')+len('mod.widgets.HagencyAlert{'):]
    results=[{'case':'static_every_kind','passed':True}]
    for language in ['en','zh-CN']:
        for dark in [False,True]:
            prefix=fixture(source+'\nmod.alert_card_actions=A\n',language)
            script=a.output/f'{language}-{"dark" if dark else "light"}.splash'
            script.write_text(prefix+f'\nmod.widgets.RINX_DARK={str(dark).lower()}\n'+SETUP.replace('@@CARD@@',card)+CASES+'\ntrue\n')
            r=subprocess.run([str(a.vm.resolve()),'eval',str(script)],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
            script.with_suffix('.log').write_text(r.stdout)
            results.append({'case':'drawn','language':language,'dark':dark,'passed':r.returncode==0})
    (a.output/'report.json').write_text(json.dumps({'checks':results},indent=2)+'\n')
    print(json.dumps({'passed':sum(r['passed'] for r in results),'total':len(results),'failed':[r for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))
if __name__=='__main__':main()
