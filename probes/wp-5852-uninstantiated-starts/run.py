#!/usr/bin/env python3
"""Uninstantiated templates that name a variable specialization: which object file calls e()?

usage: run.py NAME=COMMAND...      e.g.  run.py "clang22=clang++-22" "main=<kiln++> -fclang-compat=22"
Writes the programs to programs/, compiles each alone with `COMMAND -std=c++NN -O0 -c` and prints one table row per program and standard:
`start` = the object refers to e(), so the variable's definition is there with its start-up code; `-` = it does not."""
import os, subprocess, sys, tempfile

PRELUDE = '''int e();
template <class T> struct X { static int m; };
template <class T> int X<T>::m = e();
template <class T> int v = e();
template <class T> struct CX { static const int m; };
template <class T> const int CX<T>::m = e();
template <class T> struct IN { static inline int m = e(); };
template <class T> int g() { return X<T>::m; }
'''
NAMES = {'smem': 'X<int>::m', 'vart': 'v<int>', 'cmem': 'CX<int>::m', 'inl': 'IN<int>::m', 'fn': 'g<int>()'}
FORMS = {
    'gl_live': 'inline int k() { [](auto) { return %s; }; return 0; }',
    'gl_disc': 'inline int k() { if constexpr (false) { [](auto) { return %s; }; } return 0; }',
    'gl_ns': 'auto l = [](auto) { return %s; };',
    'ft': 'template <class U> int t() { return %s; }',
    'ft_disc': 'template <class U> int t() { if constexpr (false) { return %s; } return 0; }',
    'ct': 'template <class U> struct S { int t() { return %s; } };',
    'ct_inst': 'template <class U> struct S { int t() { return %s; } }; S<int> s;',
    'ct_dmi': 'template <class U> struct S { int t = %s; };',
    'ft_loc': 'template <class U> int t() { struct Q { int s() { return %s; } }; return 0; }',
    'ft_loc_inst': 'template <class U> int t() { struct Q { int s() { return %s; } }; return 0; } int z = t<int>();',
    'ft_disc_loc_inst': 'template <class U> int t() { if constexpr (false) { struct Q { int s() { return %s; } }; } return 0; } int z = t<int>();',
    'ft_lam': 'template <class U> int t() { [] { return %s; }; return 0; }',
    'memt': 'struct S { template <class U> int t() { return %s; } };',
    'ft_ref': 'template <class U> int t() { int &r = const_cast<int &>((const int &)%s); return r; }',
    'ft_addr': 'template <class U> auto t() { return &%s; }',
    'ft_assign': 'template <class U> int t() { int a = %s; return a; }',
}


def main():
    cc = dict(a.split('=', 1) for a in sys.argv[1:])
    os.makedirs('programs', exist_ok=True)
    print('| program | standard | ' + ' | '.join(cc) + ' |\n|' + '---|' * (len(cc) + 2))
    with tempfile.TemporaryDirectory() as d:
        for form, text in FORMS.items():
            for name, use in NAMES.items():
                if (form, name) == ('ft_addr', 'fn'):
                    continue  # not an lvalue
                src = f'programs/{form}.{name}.cpp'
                with open(src, 'w') as f:
                    f.write(PRELUDE + text % use + '\n')
                for std in (17, 20):
                    row = []
                    for c in cc.values():
                        p = subprocess.run([*c.split(), f'-std=c++{std}', '-O0', '-c', src, '-o', f'{d}/o'], capture_output=True, text=True)
                        if p.returncode:
                            row.append('error')
                            continue
                        nm = subprocess.run(['nm', '-C', f'{d}/o'], capture_output=True, text=True).stdout
                        row.append('start' if ' U e()' in nm else '-')
                    print(f'| {form}.{name} | {std} | ' + ' | '.join(row) + ' |')


main()
