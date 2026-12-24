import subprocess,glob,os,re,collections
D='PROBES/pub/spec-friend/'; O='PROBES/inst/o/s'; K='PROBES/rel/kiln++'
CC={'kiln22':[K,'-fclang-compat=22'],'kiln19':[K,'-fclang-compat=19'],'clang22':['clang++-22'],'clang19':['clang++-19'],'g++14':['g++-14'],'g++16':['WORK/usr/local/bin/g++']}
def look(c,f):
    r=subprocess.run([*CC[c],'-w','-std=c++20','-O0','-c',f,'-o',O+'.o'],capture_output=True,text=True)
    if r.returncode: return 'refused: '+(re.search(r'error: (.*)',r.stderr) or [0,'?'])[1][:60]
    nm=[l.split()[-2] for l in subprocess.run(['llvm-nm-22',O+'.o'],capture_output=True,text=True).stdout.splitlines() if re.search(r' (_Z5probeIiEiv|lab)$',l)]
    lab=' lab' if ' lab' in subprocess.run(['llvm-nm-22',O+'.o'],capture_output=True,text=True).stdout else ''
    sec=subprocess.run(['llvm-readelf-22','-S',O+'.o'],capture_output=True,text=True).stdout; x=' zork' if 'zork' in sec else ''
    l=subprocess.run([*CC[c],'-w',O+'.o','-o',O],capture_output=True,text=True)
    e=subprocess.run([O],env={'LD_LIBRARY_PATH':'WORK/usr/local/lib64'}).returncode if l.returncode==0 else 'nolink'
    ir=''
    if 'g++' not in c and '/const-' in f:
        i=subprocess.run([*CC[c],'-w','-std=c++20','-O0','-S','-emit-llvm','-o','-',f],capture_output=True,text=True).stdout
        m=re.search(r'^(?:define|declare).*@_Z5probeIiEiv\(\).*?#(\d+)',i,re.M); ir=' none' if m and re.search(r'^attributes #'+m[1]+r' = .*memory\(none\)',i,re.M) else ''
    return f'{e} {"".join(nm) or "-"}{lab}{x}{ir}'
T=collections.defaultdict(dict)
for f in sorted(glob.glob(D+'*-*-*.cpp')):
    b=os.path.basename(f)[:-4]
    for c in CC: T[b][c]=look(c,f)
for b,r in T.items():
    print(b,*(f'{c}={v}' for c,v in r.items()),'  <-- kiln22' if r['kiln22']!=r['clang22'] else '','  <-- kiln19' if r['kiln19']!=r['clang19'] else '',sep=' | ')
