# tab6.py <new> : sat keys of single headers, the use programs and the 65-header unit; main, WP-5685 (h3), new
import subprocess,re,sys,concurrent.futures as cf
P='$B/wp-5685-probes'; B={'main':'$B/bin/main-301d44dbb/kiln++','h3':P+'/h3/kiln++','new':sys.argv[1]}
L5='$B/wp-5645a-probes/lib13'
def files(lib):
    return [f'{P}/h-{h}.cpp' for h in ['memory','chrono','format','thread','ranges']+(['generator'] if lib=='14' else [])]+[L5+('/use13.cpp' if lib=='13' else '/use.cpp'),P+'/h-use.cpp','$B/wp-5674-probes/ah/all.cpp']
RX=re.compile(r'keys +key=(.*?) rows=(\d+) (?:foreign=\d+ )?(unaccounted=(\S+).* cert=(\d))$')
def run(a):
    k,f,st,lv,lib=a
    p=subprocess.run([B[k],f'--gcc-install-dir=/usr/lib/gcc/x86_64-linux-gnu/{lib}','--target=x86_64-unknown-linux-gnu',f'-std={st}',f'-fclang-compat={lv}','-fsyntax-only','-w','-fkiln-written-ref-keys','-fkiln-dump-written-refs',f],stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=900)
    d={}
    for l in p.stdout.decode(errors='replace').split('\n'):
        m=RX.match(l)
        if m: d[m[1]]=(int(m[2]),m[4],m[3],int(m[5]))
    return a,(p.returncode,d,b'share the header' in p.stderr)
J=[(k,f,s,l,b) for b in('14','13') for f in files(b) for s in('c++23','c++26') for l in('22','19') for k in B]; R={}
with cf.ThreadPoolExecutor(6) as e:
    for a,r in e.map(run,J): R[a]=r
q=lambda d:sum(v[1]=='?' for v in d.values())
for a in J:
    if a[0]!='main': continue
    m,o,n=[R[(k,)+a[1:]] for k in B]; c,d=o[1],n[1]
    bad=[k for k in c if k in d and (d[k][0]<c[k][0] or d[k][3]<c[k][3] or (c[k][1]!='?' and d[k][1]=='?'))]
    print('##',a[1].split('/')[-1],*a[2:],'rc',m[0],o[0],n[0],'dup',m[2],o[2],n[2],'keys',len(m[1]),len(c),len(d),'?',q(m[1]),q(c),q(d),'lost',len(set(c)-set(d)),'new',len(set(d)-set(c)),'bad',len(bad),bad[:2],flush=True)
    for k in c:
        if k in d and c[k]!=d[k]: print('   chg',k[:170],'|',c[k][0],c[k][2],'->',d[k][0],d[k][2])
    for k in d:
        if d[k][1]=='?': print('   ?',k[:170])
