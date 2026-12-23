import re,glob,os,shlex,runpy,sys
sys.argv=['x','a','b','c']
src=open('$B/wp-5604-probes/ident.py').read().split('def run(')[0]
exec(src)
for n,a,cwd in units():
    print(n.replace('/','__')[:-4]+'\t'+' '.join(map(shlex.quote,['-w','-fsyntax-only']+T+a)))
