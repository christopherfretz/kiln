import sys,difflib,re,collections
k=sys.argv[1]; O='$B/wp-5560-probes/corpus/'
ia={l.split('\t')[1]:l.strip().split('\t') for l in open(f'{O}main-{k}/index.tsv')}
ib={l.split('\t')[1]:l.strip().split('\t') for l in open(f'{O}new-{k}/index.tsv')}
same=ch=0; rem=collections.Counter(); bad=[]
rc=[(f,ia[f][2],ib[f][2]) for f in ia if ia[f][2]!=ib[f][2]]
miss=[(f,ia[f][2],ib[f][2]) for f in ia if any(x=='TIMEOUT' or x.startswith('-') or x in('134','137','139') for x in (ia[f][2],ib[f][2]))]; print('MISSING/abnormal',miss)
out=open(f'{O}cmp-{k}.txt','w'); nonrefl=[]; added=0
for f in ia:
    if 'TIMEOUT' in (ia[f][2],ib[f][2]): print('timeout',f); continue
    n=ia[f][0]
    a=open(f'{O}main-{k}/{n}.dump',errors='replace').read(); b=open(f'{O}new-{k}/{n}.dump',errors='replace').read()
    ea=open(f'{O}main-{k}/{n}.err',errors='replace').read(); eb=open(f'{O}new-{k}/{n}.err',errors='replace').read()
    if ea!=eb: print('STDERR differs',f)
    if a==b: same+=1; continue
    ch+=1
    if '^^' not in open('$B/worktrees/wp-5560/'+f,errors='replace').read(): nonrefl.append(f)
    A,B=a.splitlines(),b.splitlines()
    ca,cb=collections.Counter(A),collections.Counter(B)
    r=list((ca-cb).elements()); ad=list((cb-ca).elements()); added+=len(ad)
    out.write(f'== {f} -{len(r)} +{len(ad)}\n'); out.writelines('-'+x+'\n' for x in r); out.writelines('+'+x+'\n' for x in ad)
    if r: bad.append((f,len(r)))
print(len(ia),'files; same',same,'changed',ch,'lines added',added,'rc diffs',rc,'; changed without ^^ in the file:',nonrefl)
print('files with removed lines',len(bad)); [print('  ',x) for x in bad[:60]]
