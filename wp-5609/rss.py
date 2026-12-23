import sys,json,subprocess,os,threading,queue,time
sys.argv=[sys.argv[0]]+sys.argv[1:]
from measure import units,ROOT
# rss.py plan out jobs reps label=cc... : direct child (no perf wrapper), polled RssAnon/RssFile at the peak-RSS sample, wait4 maxrss
plan,out,jobs,reps=sys.argv[1],sys.argv[2],int(sys.argv[3]),int(sys.argv[4]); B=[a.split('=',1) for a in sys.argv[5:]]
q=queue.Queue(); lk=threading.Lock(); fo=open(out,'a')
for u in units(plan):
    for b in B: q.put((u,b))
def one(cmd):
    p=subprocess.Popen(cmd,cwd=ROOT,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); best=(0,0,0)
    while True:
        try: t=open(f'/proc/{p.pid}/status').read()
        except OSError: break
        d={l.split(':')[0]:int(l.split()[1]) for l in t.splitlines() if l.startswith(('VmRSS','RssAnon','RssFile'))}
        if 'VmRSS' not in d: break
        if d['VmRSS']>best[0]: best=(d['VmRSS'],d['RssAnon'],d['RssFile'])
        time.sleep(0.001)
    _,_,ru=os.wait4(p.pid,0); p.returncode=0
    return (ru.ru_maxrss,)+best
def w():
    while True:
        try: (i,f,fl,m),(b,cc)=q.get_nowait()
        except queue.Empty: return
        fl=[x.replace('%B',b) for x in fl]
        r=[one([cc]+fl+[f]) for _ in range(reps)]
        with lk: fo.write(json.dumps(dict(id=i,build=b,rss=r))+'\n'); fo.flush()
T=[threading.Thread(target=w) for _ in range(jobs)]; [t.start() for t in T]; [t.join() for t in T]
