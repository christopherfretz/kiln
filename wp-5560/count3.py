import re,subprocess,sys,time
K='$B/bin/main-301d44dbb/kiln++'
# token after ^^ (last identifier of a plain qualified name) with no row at its position
tot={}
for f in sys.argv[1:]:
    src=open(f).read()
    d=dict(re.findall(r'//@ (std|args): *(.*)',src)); r=subprocess.run([K,'-std='+d.get('std','c++26').strip(),*d.get('args','').split(),'--gcc-toolchain=$B/gcc16/usr/local','-I$B/worktrees/wp-5560/tests/support','-fsyntax-only','-fkiln-dump-written-refs',f],capture_output=True,text=True)
    rows=[l for l in r.stdout.splitlines() if re.match(r'\d+:\d+-',l)]
    main={tuple(map(int,re.match(r'(\d+):(\d+)-',l).groups())) for l in rows}
    n=miss=0; ex=[]
    for i,l in enumerate(src.splitlines(),1):
        s=l.split('//')[0]
        for m in re.finditer(r'\^\^\s*(?:typename\s+|template\s+)?((?:::)?(?:\w+(?:<[^<>;]*>)?::)*(?:template\s+)?)(\w+|operator\S+)',s):
            w=m[2]
            if w in('int','void','const','unsigned','char','bool','long','double','float','decltype','struct','short','signed','auto') : continue
            n+=1; col=m.start(2)+1
            if (i,col) not in main: miss+=1; ex.append(f'{i}:{col} {w}')
    print(f'{f.split("/")[-1]:40} rc={r.returncode} rows={len(rows)} operand-names={n} without-row={miss} {ex[:4]}')
