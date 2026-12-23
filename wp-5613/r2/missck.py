# every new spec-miss line of a diff dir: is the source name there the end of a ^^ operand, and does the table have any row that starts there?
import sys,glob,re,os,collections
D=sys.argv[1]; T=collections.Counter(); per=collections.OrderedDict()
for a in sorted(glob.glob(D+'/*.dump.A')):
    n=os.path.basename(a)[:-7]; f=re.sub(r'\.(22|19)$','',n)
    A=open(a,errors='replace').read().splitlines(); B=open(a[:-1]+'B',errors='replace').read().splitlines()
    new=(collections.Counter(l for l in B if l.startswith('spec-miss'))-collections.Counter(l for l in A if l.startswith('spec-miss')))
    lost=(collections.Counter(l for l in A if l.startswith('spec-miss'))-collections.Counter(l for l in B if l.startswith('spec-miss')))
    if not new and not lost: continue
    src=glob.glob('maintree/tests/conformance/'+f.replace('tests_conformance_','').replace('_','?',1)) or glob.glob('maintree/tests/conformance/*/'+f.split('_',3)[-1]) 
    s=open(src[0]).read().splitlines() if src else None
    for l,c in new.items():
        m=re.match(r'spec-miss  (?:([^:]+):)?(\d+):(\d+) spec=(.*) frame=(.*)$',l)
        if not m: T['?? '+l[:150]]+=c; continue
        o,ln,co,sp,fr=m[1],int(m[2]),int(m[3]),m[4],m[5]; S=s
        if o:
            T['in header '+os.path.basename(o)]+=c
            h=[p for p in(glob.glob('maintree/tests/conformance/**/'+os.path.basename(o),recursive=True)[:1]+[o])+['maintree/'+o]+[os.path.join(os.path.dirname(src[0]),o)] if os.path.isfile(p)]
            if not h: T['HEADER NOT FOUND '+o]+=c; continue
            S=open(h[0]).read().splitlines()
        m=[None,ln,co,sp,fr]
        rows=[x for x in B if re.match((re.escape(o)+':' if o else '')+rf'{ln}:{co}-',x)]
        pre=S[ln-1][:co-1]; refl='^^' in pre
        T['new']+=c; T['in ^^' if refl else 'NOT in ^^']+=c; T['has a row' if rows else 'no row at the name']+=c; T['frame '+m[4]]+=c; T['twice' if c>1 else 'once']+=1
        per.setdefault((f.replace('tests_conformance_','').replace('_','/',1)+(' <'+os.path.basename(o)+'>' if o else ''),ln,S[ln-1][max(0,co-14):co+12].strip()),[]).append((n[-2:],m[3][:40],c,rows[:1]))
    T['lost']+=sum(lost.values())
print(dict(T))
for k,v in per.items(): print(k,len([x for x in v if x[0]=='22']),[x[3] for x in v if x[3]][:1])
