# run.py <kiln++> [filter]: rows where kiln's (verdict, first error line+text) differs from clang at level 22 (or 19 with l=19); clang answers are cached
import subprocess,sys,os,json,hashlib,concurrent.futures as F
from gen import gen
k=sys.argv[1]; flt=sys.argv[2] if len(sys.argv)>2 else ''; lv=os.environ.get('LV','22'); std=os.environ.get('STD','20')
T='--target=x86_64-unknown-linux-gnu'; cf=f'clang-{lv}-{std}.json'
cache=json.load(open(cf)) if os.path.exists(cf) else {}
def comp(c,src):
    r=subprocess.run(c+[T,'-std=c++'+std,'-fsyntax-only','-w','-x','c++','-'],input=src,capture_output=True,text=True)
    es=[]
    for l in r.stderr.splitlines():
        if ' error: ' in l or 'error: ' in l:
            p=l.split(':'); es.append((p[1] if p[1:] else '?')+' '+l.split('error: ')[-1])
    return [r.returncode,es[:4]]
def job(a):
    n,s=a; h=hashlib.sha1(s.encode()).hexdigest()
    if h not in cache: cache[h]=comp(['clang++-'+lv],s)
    return n,cache[h],comp([k,'-fclang-compat='+lv],s)
rows=[r for r in gen() if flt in r[0]]; bad=verd=0
with F.ThreadPoolExecutor(8) as p:
    for n,c,x in p.map(job,rows):
        v=(c[0]==0)!=(x[0]==0); verd+=v
        if v or c[1]!=x[1]:
            bad+=1; print('VERDICT' if v else 'text   ',n,'| clang',c[1][:2] or 'OK','| kiln',x[1][:2] or 'OK')
json.dump(cache,open(cf,'w'))
print(f'{len(rows)} rows, {verd} verdict differences, {bad-verd} text-only')
