#!/usr/bin/env python3
"""run.py NAME=COMMAND ...   one compiler run per program: `COMMAND -std=c++20 -w -O0 -fPIC -c X.cpp`; prints what the object says.
Symbol facts: name:binding:visibility:section, +R = SHF_GNU_RETAIN; arr= the .init_array/.fini_array sections; tls= the relocations of v.
Programs named *-run-*: linked and run, the output is printed."""
import glob,re,subprocess,sys,shlex,tempfile,os
CC=[a.split('=',1) for a in sys.argv[1:]]; want=re.compile(r'^(lab|v|_Z\w*?1[fv]\w*|_ZL?1[fv]\w*|_ZN\w*1[fv]\w*)$')
def sh(c): return subprocess.run(c,capture_output=True,text=True,timeout=120)
def facts(o):
    t=sh(['readelf','-W','-S','-s','-r',o]).stdout; sec={}
    for m in re.finditer(r'^\s+\[\s*(\d+)\]\s+(\S*)\s+(\S+)\s+[0-9a-f]+\s+\S+\s+\S+\s+\S+\s+([A-Za-z]*)\s',t,re.M): sec[m[1]]=(m[2],m[4])
    out=[]
    for m in re.finditer(r'^\s*\d+:\s+\S+\s+\S+\s+(\w+)\s+(\w+)\s+(\w+)\s+(\S+)\s+(\S+)',t,re.M):
        ty,b,v,i,n=m.groups()
        if ty in('SECTION','FILE') or not want.match(n): continue
        s=sec.get(i,(i,'')); out.append(f"{n}:{b}:{v}:{re.sub(r'[.](_Z.*|v|lab)$','',s[0])}{'+R' if 'R' in s[1] else ''}")
    arr=sorted({s[0] for s in sec.values() if re.match(r'[.](init|fini)_array',s[0])})
    tl=sorted({m[1] for m in re.finditer(r'R_X86_64_(TLSGD|TLSLD|GOTTPOFF|TPOFF32)\s+\S+\s+v\b',t)})
    return (' '.join(sorted(out)) or '(no symbol)')+(' arr='+','.join(arr) if arr else '')+(' tls='+','.join(tl) if tl else '')
with tempfile.TemporaryDirectory() as T:
    for f in sorted(glob.glob('*.cpp'),key=lambda x:(int(x[1:x.index('-')]),x)):
        rows=[]
        for n,c in CC:
            o=T+'/x'; run='-run-' in f
            r=sh(shlex.split(c)+['-std=c++20','-w','-O0','-fPIC']+([] if run else ['-c'])+[f,'-o',o])
            if r.returncode: m=re.search(r'error: (.*)',r.stderr); a='error: '+(m[1] if m else str(r.returncode))
            elif run: a='prints '+repr(sh([o]).stdout.split('\n')[:-1])
            else: a=facts(o)
            rows.append((n,a))
        print('##',f[:-4]); seen=[]
        for n,a in rows:
            if a not in seen: seen.append(a); print('   ',', '.join(m for m,b in rows if b==a)+':',a)
