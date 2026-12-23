import re,subprocess,shlex,collections
bad=collections.Counter()
for l in open('out3/corpus.cmp'):
    m=re.match(r'(\S+): (\w+) Undecided\(([^)]*)\)',l)
    if m: bad[m[1],m[3]]+=1
args=dict(l.rstrip('\n').split('\t',1) for l in open('corpus.list'))
c=collections.Counter()
for (n,y),k in bad.items():
    rc=subprocess.run(['bin3/kiln++']+shlex.split(args[n]),capture_output=True).returncode
    c[y,'compiles' if rc==0 else 'error unit']+=k
    if rc==0: print(n,y,k)
print(c)
