import subprocess,glob,sys
A,B='$B/wp-5685-probes/h3/kiln++',sys.argv[1]; n=d=0
for f in sorted(glob.glob('*.cpp')):
  for lv in('22','19'):
    for st in('c++20','c++23','c++26'):
      for k in([],['-fkiln-written-ref-keys']):
        r=[subprocess.run([K,'--target=x86_64-unknown-linux-gnu','-fclang-compat='+lv,'-std='+st,'-fsyntax-only','-w','-fkiln-dump-written-refs',*k,f],capture_output=True) for K in(A,B)]
        n+=1
        if (r[0].returncode,r[0].stdout)!=(r[1].returncode,r[1].stdout):
          d+=1; x,y=[set(q.stdout.decode().split('\n')) for q in r]; print(f,lv,st,bool(k),len(x-y),len(y-x)); 
          if d<3: [print('  -',l[:230]) for l in sorted(x-y)]; [print('  +',l[:230]) for l in sorted(y-x)]
print(n,'compared',d,'differ')
