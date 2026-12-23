import os,sys
r={}
for p in os.listdir('/proc'):
    if p.isdigit():
        try: s=open(f'/proc/{p}/stat').read(); r[int(p)]=int(s.rsplit(')',1)[1].split()[1])
        except OSError: pass
o=[int(sys.argv[1])]
for x in o: o+=[c for c,pp in r.items() if pp==x]
for x in o:
    try: print(x,open(f'/proc/{x}/cmdline').read().replace('\0',' ')[:120])
    except OSError: pass
