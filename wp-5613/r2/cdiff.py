import subprocess,sys,re,os,collections
M,H=sys.argv[1:3]; seen=collections.Counter(); ex={}
for f in sorted(os.listdir('matrix')):
    if '-once.' not in f: continue
    std=re.search(r'\.(c\+\+\d\d)\.cpp$',f)[1]
    r=[subprocess.run([k,'--target=x86_64-unknown-linux-gnu','-std='+std,'-fsyntax-only','-fkiln-written-ref-keys','-fkiln-dump-written-refs']+(['-freflection'] if std=='c++26' else [])+['matrix/'+f],capture_output=True,text=True) for k in(M,H)]
    if r[0].returncode<0 or r[1].returncode<0: continue
    a,b=[collections.Counter(x.stdout.splitlines()) for x in r]
    for s,d in(('-',a-b),('+',b-a)):
        for l in d:
            c=re.sub(r'key=\S.*?( rows=| place=| delegation=| root| fail=| unaccounted-misses| discarded-only)',r'\1',l)
            c=s+f.split('-')[0]+'|'+re.sub(r'\d+:\d+(-\d+:\d+)?','L',c)[:110]
            seen[c]+=1; ex.setdefault(c,(f,l))
for c,n in sorted(seen.items(),key=lambda x:x[0][1:]): print(n,c,'   ',ex[c][0],ex[c][1][:260] if len(sys.argv)>3 else '')
