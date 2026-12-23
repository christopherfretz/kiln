import subprocess,os,sys,time
# rsssplit.py cc flags... : direct child (no perf); poll /proc status, report the last sample with the largest VmRSS
best=None; n=0
for rep in range(3):
    p=subprocess.Popen(sys.argv[1:],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); 
    while True:
        try: t=open(f'/proc/{p.pid}/status').read()
        except OSError: break
        d={l.split(':')[0]:l.split()[1] for l in t.splitlines() if l.startswith(('VmRSS','RssAnon','RssFile','VmHWM'))}
        if 'VmRSS' not in d:
            break
        n+=1
        if not best or int(d['VmRSS'])>int(best['VmRSS']): best=d
    p.wait()
print({k:'%.1fMB'%(int(v)/1024) for k,v in best.items()},n)
