# covlist.py <kd prefix>: every coverage point that differs WP-5685 -> WP-5686, with main's state, at both levels
import json,re,subprocess,shlex,sys
R='$B/worktrees/wp-5645/'; M='$B/bin/main-301d44dbb/kiln++'; D={}
for lv in('22','19'):
    for l in open(f'$B/wp-5686-probes/kd/{sys.argv[1]}-{lv}.jsonl'):
        r=json.loads(l)
        if not r.get('cov'): continue
        f=r['f']; s=open(R+f).read(); m=re.search(r'^//@ std: *(\S+)',s,re.M); a=['-std='+(m[1] if m else 'c++26')]
        for x in re.findall(r'^//@ args: *(.*)$',s,re.M): a+=[y for y in shlex.split(x) if '%{' not in y and not y.startswith(('-fclang-compat','--target','-fkiln-dump','-fkiln-written'))]
        p=subprocess.run([M,'--target=x86_64-unknown-linux-gnu','-fclang-compat='+lv,*a,'-fsyntax-only','-w','-fkiln-written-ref-keys','-fkiln-dump-written-refs','-fkiln-dump-selection-coverage',f],cwd=R,capture_output=True,text=True,timeout=600)
        c=dict(re.findall(r'^coverage  (\S+)  (.*)$',p.stdout,re.M))
        for pt,o,n in r['cov']: D.setdefault((f,pt),{})[lv]=(c.get(pt),o,n)
st=lambda x:(x or '(none)').split(' part=')[0]
def cls(t): return 'better' if st(t[2])=='complete' and st(t[1])!='complete' else 'worse' if st(t[1])=='complete' and st(t[2])!='complete' else 'other'
G={}
for (f,pt),d in D.items():
    v={tuple(map(st,t)) for t in d.values()}
    G.setdefault((cls(list(d.values())[0]),len(d),len(v)),[]).append((f,pt,sorted(v)))
for k in sorted(G):
    print('##',k[0],'levels',k[1],'variants',k[2],':',len(G[k]))
    for f,pt,v in sorted(G[k]): print('  ',f.replace('tests/conformance/',''),pt,' | '.join(' -> '.join(x) for x in v))
