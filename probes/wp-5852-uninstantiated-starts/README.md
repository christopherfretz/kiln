# Variables started by templates that are never instantiated

A non-dependent name of a static data member or variable template
specialization in a template makes kiln define the variable, with its start-up
code, when the template is defined. clang 22, clang 19 and GCC 14.2 define it
only when the template is instantiated:

```cpp
int e();
template <class T> struct X { static int m; };
template <class T> int X<T>::m = e();
template <class U> int t() { return X<int>::m; }   // never used
```

kiln: `X<int>::m` is defined and `e()` runs at start-up. The others: nothing.

79 programs, 16 forms of template by 5 kinds of name; 42 differ, the same 42 at
levels 22 and 19 and in C++17 and C++20:

- Differ: `smem` (a static data member), `vart` (a variable template) and `inl`
  (an inline static data member) in 14 of the 16 forms.
- Agree: `cmem` (a `const` static data member, which may be usable in constant
  expressions, so clang instantiates it too), `fn` (the variable is named only
  in the body of a function template), `ft_disc` (a discarded statement of the
  template itself) and `ft_loc_inst` (the template is instantiated).

`main` is main at 940d45fde, `branch` is the branch of WP-5852
(53433dd8e); they agree in all rows.

## Command

Each program is compiled alone, without `-w`:

    <compiler> -std=c++17 -O0 -c programs/<program>.cpp -o o      (and -std=c++20)
    nm -C o | grep ' U e()'                                       (found: `start`)

kiln with `-fclang-compat=22` and `-fclang-compat=19`. All rows again:

    python3 run.py "clang22=clang++-22" "clang19=clang++-19" "gcc14=g++-14" \
        "main22=<kiln++> -fclang-compat=22" "main19=<kiln++> -fclang-compat=19"

Host x86_64 Linux; clang 22.1.8, GCC 14.2. No program gives an error.

## Where

`Sema::note_var_referenced` (crates/kiln_sema/src/templ/class.rs) decides
`odr` without asking whether it is in a template definition. An instantiation
that keeps the pattern's node (`reference_shared_decl`,
crates/kiln_sema/src/templ/subst/shared.rs) does not call it for a variable: a
cure has to show that no start of an instantiated template is lost there.

## Table

| program | standard | clang22 | clang19 | gcc14 | main22 | main19 | branch22 | branch19 | differs |
|---|---|---|---|---|---|---|---|---|---|
| gl_live.smem | 17 | - | - | - | start | start | start | start | **yes** |
| gl_live.smem | 20 | - | - | - | start | start | start | start | **yes** |
| gl_live.vart | 17 | - | - | - | start | start | start | start | **yes** |
| gl_live.vart | 20 | - | - | - | start | start | start | start | **yes** |
| gl_live.cmem | 17 | start | start | - | start | start | start | start |  |
| gl_live.cmem | 20 | start | start | - | start | start | start | start |  |
| gl_live.inl | 17 | - | - | - | start | start | start | start | **yes** |
| gl_live.inl | 20 | - | - | - | start | start | start | start | **yes** |
| gl_live.fn | 17 | - | - | - | - | - | - | - |  |
| gl_live.fn | 20 | - | - | - | - | - | - | - |  |
| gl_disc.smem | 17 | - | - | - | start | start | start | start | **yes** |
| gl_disc.smem | 20 | - | - | - | start | start | start | start | **yes** |
| gl_disc.vart | 17 | - | - | - | start | start | start | start | **yes** |
| gl_disc.vart | 20 | - | - | - | start | start | start | start | **yes** |
| gl_disc.cmem | 17 | start | start | - | start | start | start | start |  |
| gl_disc.cmem | 20 | start | start | - | start | start | start | start |  |
| gl_disc.inl | 17 | - | - | - | start | start | start | start | **yes** |
| gl_disc.inl | 20 | - | - | - | start | start | start | start | **yes** |
| gl_disc.fn | 17 | - | - | - | - | - | - | - |  |
| gl_disc.fn | 20 | - | - | - | - | - | - | - |  |
| gl_ns.smem | 17 | - | - | - | start | start | start | start | **yes** |
| gl_ns.smem | 20 | - | - | - | start | start | start | start | **yes** |
| gl_ns.vart | 17 | - | - | - | start | start | start | start | **yes** |
| gl_ns.vart | 20 | - | - | - | start | start | start | start | **yes** |
| gl_ns.cmem | 17 | start | start | start | start | start | start | start |  |
| gl_ns.cmem | 20 | start | start | start | start | start | start | start |  |
| gl_ns.inl | 17 | - | - | - | start | start | start | start | **yes** |
| gl_ns.inl | 20 | - | - | - | start | start | start | start | **yes** |
| gl_ns.fn | 17 | - | - | - | - | - | - | - |  |
| gl_ns.fn | 20 | - | - | - | - | - | - | - |  |
| ft.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ft.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ft.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ft.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ft.cmem | 17 | start | start | - | start | start | start | start |  |
| ft.cmem | 20 | start | start | - | start | start | start | start |  |
| ft.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ft.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ft.fn | 17 | - | - | - | - | - | - | - |  |
| ft.fn | 20 | - | - | - | - | - | - | - |  |
| ft_disc.smem | 17 | - | - | - | - | - | - | - |  |
| ft_disc.smem | 20 | - | - | - | - | - | - | - |  |
| ft_disc.vart | 17 | - | - | - | - | - | - | - |  |
| ft_disc.vart | 20 | - | - | - | - | - | - | - |  |
| ft_disc.cmem | 17 | start | start | - | start | start | start | start |  |
| ft_disc.cmem | 20 | start | start | - | start | start | start | start |  |
| ft_disc.inl | 17 | - | - | - | - | - | - | - |  |
| ft_disc.inl | 20 | - | - | - | - | - | - | - |  |
| ft_disc.fn | 17 | - | - | - | - | - | - | - |  |
| ft_disc.fn | 20 | - | - | - | - | - | - | - |  |
| ct.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ct.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ct.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ct.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ct.cmem | 17 | start | start | - | start | start | start | start |  |
| ct.cmem | 20 | start | start | - | start | start | start | start |  |
| ct.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ct.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ct.fn | 17 | - | - | - | - | - | - | - |  |
| ct.fn | 20 | - | - | - | - | - | - | - |  |
| ct_inst.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ct_inst.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ct_inst.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ct_inst.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ct_inst.cmem | 17 | start | start | - | start | start | start | start |  |
| ct_inst.cmem | 20 | start | start | - | start | start | start | start |  |
| ct_inst.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ct_inst.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ct_inst.fn | 17 | - | - | - | - | - | - | - |  |
| ct_inst.fn | 20 | - | - | - | - | - | - | - |  |
| ct_dmi.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ct_dmi.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ct_dmi.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ct_dmi.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ct_dmi.cmem | 17 | start | start | start | start | start | start | start |  |
| ct_dmi.cmem | 20 | start | start | start | start | start | start | start |  |
| ct_dmi.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ct_dmi.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ct_dmi.fn | 17 | - | - | - | - | - | - | - |  |
| ct_dmi.fn | 20 | - | - | - | - | - | - | - |  |
| ft_loc.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ft_loc.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ft_loc.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ft_loc.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ft_loc.cmem | 17 | start | start | - | start | start | start | start |  |
| ft_loc.cmem | 20 | start | start | - | start | start | start | start |  |
| ft_loc.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ft_loc.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ft_loc.fn | 17 | - | - | - | - | - | - | - |  |
| ft_loc.fn | 20 | - | - | - | - | - | - | - |  |
| ft_loc_inst.smem | 17 | start | start | start | start | start | start | start |  |
| ft_loc_inst.smem | 20 | start | start | start | start | start | start | start |  |
| ft_loc_inst.vart | 17 | start | start | start | start | start | start | start |  |
| ft_loc_inst.vart | 20 | start | start | start | start | start | start | start |  |
| ft_loc_inst.cmem | 17 | start | start | start | start | start | start | start |  |
| ft_loc_inst.cmem | 20 | start | start | start | start | start | start | start |  |
| ft_loc_inst.inl | 17 | start | start | start | start | start | start | start |  |
| ft_loc_inst.inl | 20 | start | start | start | start | start | start | start |  |
| ft_loc_inst.fn | 17 | start | start | start | start | start | start | start |  |
| ft_loc_inst.fn | 20 | start | start | start | start | start | start | start |  |
| ft_disc_loc_inst.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ft_disc_loc_inst.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ft_disc_loc_inst.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ft_disc_loc_inst.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ft_disc_loc_inst.cmem | 17 | start | start | - | start | start | start | start |  |
| ft_disc_loc_inst.cmem | 20 | start | start | - | start | start | start | start |  |
| ft_disc_loc_inst.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ft_disc_loc_inst.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ft_disc_loc_inst.fn | 17 | - | - | - | - | - | - | - |  |
| ft_disc_loc_inst.fn | 20 | - | - | - | - | - | - | - |  |
| ft_lam.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ft_lam.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ft_lam.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ft_lam.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ft_lam.cmem | 17 | start | start | - | start | start | start | start |  |
| ft_lam.cmem | 20 | start | start | - | start | start | start | start |  |
| ft_lam.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ft_lam.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ft_lam.fn | 17 | - | - | - | - | - | - | - |  |
| ft_lam.fn | 20 | - | - | - | - | - | - | - |  |
| memt.smem | 17 | - | - | - | start | start | start | start | **yes** |
| memt.smem | 20 | - | - | - | start | start | start | start | **yes** |
| memt.vart | 17 | - | - | - | start | start | start | start | **yes** |
| memt.vart | 20 | - | - | - | start | start | start | start | **yes** |
| memt.cmem | 17 | start | start | - | start | start | start | start |  |
| memt.cmem | 20 | start | start | - | start | start | start | start |  |
| memt.inl | 17 | - | - | - | start | start | start | start | **yes** |
| memt.inl | 20 | - | - | - | start | start | start | start | **yes** |
| memt.fn | 17 | - | - | - | - | - | - | - |  |
| memt.fn | 20 | - | - | - | - | - | - | - |  |
| ft_ref.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ft_ref.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ft_ref.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ft_ref.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ft_ref.cmem | 17 | start | start | start | start | start | start | start |  |
| ft_ref.cmem | 20 | start | start | start | start | start | start | start |  |
| ft_ref.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ft_ref.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ft_ref.fn | 17 | - | - | - | - | - | - | - |  |
| ft_ref.fn | 20 | - | - | - | - | - | - | - |  |
| ft_addr.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ft_addr.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ft_addr.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ft_addr.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ft_addr.cmem | 17 | start | start | - | start | start | start | start |  |
| ft_addr.cmem | 20 | start | start | - | start | start | start | start |  |
| ft_addr.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ft_addr.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ft_assign.smem | 17 | - | - | - | start | start | start | start | **yes** |
| ft_assign.smem | 20 | - | - | - | start | start | start | start | **yes** |
| ft_assign.vart | 17 | - | - | - | start | start | start | start | **yes** |
| ft_assign.vart | 20 | - | - | - | start | start | start | start | **yes** |
| ft_assign.cmem | 17 | start | start | start | start | start | start | start |  |
| ft_assign.cmem | 20 | start | start | start | start | start | start | start |  |
| ft_assign.inl | 17 | - | - | - | start | start | start | start | **yes** |
| ft_assign.inl | 20 | - | - | - | start | start | start | start | **yes** |
| ft_assign.fn | 17 | - | - | - | - | - | - | - |  |
| ft_assign.fn | 20 | - | - | - | - | - | - | - |  |
