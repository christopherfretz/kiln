# stop.py <pid file> <word>: stop my own script by its PID file, with its children
import os,sys,subprocess
r=int(open(sys.argv[1]).read()); assert sys.argv[2].encode() in open(f'/proc/{r}/cmdline','rb').read()
ps={}
for l in subprocess.run(['ps','-eo','pid=,ppid='],capture_output=True,text=True).stdout.splitlines():
    a,b=map(int,l.split()); ps.setdefault(b,[]).append(a)
o=[]
def w(p):
    o.append(p); [w(c) for c in ps.get(p,[])]
w(r)
for p in o:
    try: print(p,open(f'/proc/{p}/cmdline','rb').read().replace(b'\0',b' ')[:100].decode()); os.kill(p,15)
    except (ProcessLookupError,FileNotFoundError): pass
