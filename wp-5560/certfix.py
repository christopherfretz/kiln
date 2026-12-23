# certfix.py <dir under corpus>: certificates of the keys pass before the fix (new-1, new3-1), on main, and after it
import os,sys
s=open('$B/wp-5560-probes/cert.py').read(); exec(s[:s.index("for l in open(O+'main-1")])
D=sys.argv[1]; name={}
for t in('','3'):
    for l in open(f'{O}new{t}-1/index.tsv'): h,f=l.split('\t')[:2]; name[h]=(t,f)
files=keys=0; lost=[]; gained=[]; other=[]; mlost=[]; mgained=[]; nob=[]
for x in sorted(os.listdir(O+D)):
    if not x.endswith('.dump'): continue
    h=x[:-5]
    if h not in name: nob.append(h); continue
    t,f=name[h]; a=get(f'{O}new{t}-1/{x}')[0]; m=get(f'{O}main{t}-1/{x}')[0]; b=get(f'{O}{D}/{x}')[0]; files+=1; keys+=len(b)
    for old,l,g in((a,lost,gained),(m,mlost,mgained)):
        for k in old.keys()|b.keys():
            p,q=old.get(k),b.get(k)
            if p!=q: (l if (p,q)==('1','0') else g if (p,q)==('0','1') else other).append((f,k,p,q))
print('files',files,'keys',keys,'no baseline',len(nob))
print('against before the fix: lost',len(lost),'gained',len(gained)); [print('  LOST',z) for z in lost]; [print('  GAINED',z) for z in gained]
print('against main: lost',len(mlost),'gained',len(mgained),'other',len(other)); [print('  OTHER',z) for z in other]
