# norm.py <dir>: differences left after the resource path and crash file names are normalised
import os,sys,re,collections
D=sys.argv[1]; c=collections.Counter(); L=[]
n=lambda b: re.sub(rb'$T/([\w.-]+)-[0-9a-f]{6}\.(ii|sh)',rb'\1.\2',re.sub(rb'kiln 1\.4\.0 \([0-9a-f]{12}\)',b'kiln',re.sub(rb'$B/worktrees/[\w.-]+/resource/',b'RES/',b)))
for f in sorted(os.listdir(D)):
    if f.endswith('.A'):
        a,b=(open(f'{D}/{f[:-1]}{x}','rb').read() for x in 'AB')
        if n(a)==n(b): c['only the resource path, commit or crash file name']+=1
        else:
            sm=lambda t:[l for l in n(t).split(b'\n') if b'spec-miss' not in l]
            k='only spec-miss lines' if sm(a)==sm(b) else 'other'; c[k]+=1
            if k=='other': L.append(f[:-2])
print(dict(c)); print(*L,sep='\n')
