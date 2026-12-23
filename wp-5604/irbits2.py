import re,collections,glob,os
src={}
for d in ('probes','support142','more','allstd'):
    for f in glob.glob(f'out3/{d}/*.off.sum'): src[os.path.basename(f)[:-8]]=(d,f)
c=collections.Counter(); per=collections.defaultdict(set)
for l in open('ir2.txt'):
    m=re.match(r'(\S+) (19|22) total=(\d+) inst=(\d+) \|(.*)',l); d,f=src[m[1]]
    b=tuple(map(int,re.findall(r'(?:startup|actions)=(\d)',open(f).read())[:2])); i=(int(int(m[4])>0),int(int(m[3])>1))
    k='equal' if b==i else 'LESS' if b[0]<i[0] or b[1]<i[1] else 'more'
    c[d,m[2],k,'bits',b,'ir',i]+=1; per[m[1]].add((m[3],m[4]))
    if k!='equal' and m[2]=='22': print(k,m[1],b,i,m[5][:160])
for k,v in sorted(c.items(),key=str): print(k,v)
print('19/22 differ:',[n for n,s in per.items() if len(s)>1])
