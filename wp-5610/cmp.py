import sys
P='$B/wp-5610-probes/out/'; std=sys.argv[1]; labs=sys.argv[2].split(','); sfx=sys.argv[3] if len(sys.argv)>3 else 'txt'
T=[dict(l.split() for l in open(f'{P}{l}.{std}.{sfx}')) for l in labs]
for n in T[0]:
    v=[t.get(n,'?') for t in T]
    print(('  ' if len(set(v))==1 else '* ')+f'{n:28}',' | '.join(f'{x:6}' for x in v))
