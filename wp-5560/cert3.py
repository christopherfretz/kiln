import re
O='$B/wp-5560-probes/corpus/'; n=0; ch=[]; pl=[]
def get(p):
    c={}; q={}
    for l in open(p,errors='replace'):
        if l.startswith('keys  key='):
            if ' cert=' in l and ' rows=' in l: c[l[10:l.index(' rows=')]]=l.rstrip().split(' cert=')[1].split()[0]
            if ' place=' in l: q[l[10:l.index(' place=')]]=l.split(' place=')[1].split()[0]
    return c,q
idx=lambda w,t:{l.split('\t')[1]:(l.split('\t')[0],t) for l in open(f'{O}{w}{t}-1/index.tsv')}
ia,ib=[{**idx(w,''),**idx(w,'3')} for w in('main','new')]
for f,(h,t) in ia.items():
    (a,x),(b,y)=get(f'{O}main{t}-1/{h}.dump'),get(f'{O}new{t}-1/{h}.dump'); n+=len(a)
    ch+=[(f,k,a.get(k),b.get(k)) for k in a.keys()|b.keys() if a.get(k)!=b.get(k)]
    pl+=[(f,k,x.get(k),y.get(k)) for k in x.keys()|y.keys() if x.get(k)!=y.get(k)]
print('files',len(ia),'keys',n,'cert changed',ch); print('place changed'); [print(z) for z in pl]
