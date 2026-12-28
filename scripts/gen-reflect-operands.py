#!/usr/bin/env python3
"""Prints a translation unit with many reflection operands (WP-5560).

    scripts/gen-reflect-operands.py [N] [--control] > operands.cpp

N functions `f<i>`, each reflected once (`^^f<i>`), and N classes `S<i>`,
each reflecting its member through one variable template (`^^T::a`): N
entries for the operands and N per specialization (spec/ast.md §18.4.1).
`--control` prints the same names behind `&` instead of `^^`. The
reflection shapes of bench/reflect reflect types, whose entries are older,
so they cannot show what these entries cost. Compile with

    kiln++ -std=c++26 -freflection -fsyntax-only [-fkiln-written-refs] operands.cpp
"""

import sys


def main() -> None:
    args = [a for a in sys.argv[1:] if a != "--control"]
    n = int(args[0]) if args else 20000
    op = "&" if "--control" in sys.argv else "^^"
    print(f"template<class T> constexpr auto member = {op}T::a;")
    for i in range(n):
        print(f"int f{i}(); constexpr auto r{i} = {op}f{i};")
        print(f"struct S{i} {{ int a; }}; constexpr auto m{i} = member<S{i}>;")


main()
