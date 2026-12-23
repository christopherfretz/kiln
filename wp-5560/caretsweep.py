# keys pass of every conformance file whose dump has a marked row (files where `^^` was read), at bin/final
import subprocess,os,re,sys,resource
exec(open('$B/wp-5560-probes/corpus3.py').read().split("L=subprocess.run")[0])
P='$B/wp-5560-probes/corpus/'
L=[]
for t in('','3'):
    for l in open(f'{P}new{t}-1/index.tsv'):
        h,f=l.split('\t')[:2]
        if b' op=^^' in open(f'{P}new{t}-1/{h}.dump','rb').read(): L.append(f)
L=sorted(set(L)|set(open('$B/wp-5560-probes/caret.txt').read().split()))
if len(sys.argv)>4: L=L[:int(sys.argv[4])]
with ThreadPoolExecutor(8) as ex: open(f'{O}/index.tsv','w').write('\n'.join(ex.map(one,L))+'\n')
print(len(L))
