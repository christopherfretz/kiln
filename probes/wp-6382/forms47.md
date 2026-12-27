# The 47 operands with the pack below them

As the argument of an alias in a member template with its own pack: `template <class... T> struct O { template <class... U> static int g(Ct<(OPERAND), U, char>...); };`. The entries say what the symbol of `g` holds; where a kiln has the expression, its encoding follows. The table is the one in the text of PR #2038, taken before round 1 of its review and before WP-5832 was in the main compared here; take the kiln columns again. The programs: `forms47.py`.

| operand | clang 19 | clang 22 | g++ 14 | g++ 16.1 | main at 19 | main at 22 | WP-6382 at 19 | WP-6382 at 22 |
|---|---|---|---|---|---|---|---|---|
| `alignof(F<int, decltype(T::x)>) == 4` | value | value | expression | expression | value | expression `XeqatiLi4E` | value | expression `XeqatiLi4E` |
| `__array_rank(F<int[2], decltype(T::x)>) == 1` | crash | value | rejected | rejected | value | value | value | value |
| `__builtin_bit_cast(bool, (sizeof(V<decltype(T::x)> *) == 8))` | value | value | rejected | rejected | value | rejected | value | rejected |
| `__builtin_bit_cast(F<bool, decltype(T::x)>, true)` | value | value | rejected | rejected | value | rejected | value | rejected |
| `__builtin_expect((sizeof(V<decltype(T::x)> *) == 8), 1)` | value | value | expression | expression | value | expression `XclL_Z16__builtin_expectEeqstPvLi8ELi1EE` | value | expression `XclL_Z16__builtin_expectEeqstPvLi8ELi1EE` |
| `__builtin_choose_expr(true, (sizeof(V<decltype(T::x)> *) == 8), false)` | value | value | rejected | rejected | value | rejected | value | rejected |
| `__builtin_choose_expr((sizeof(V<decltype(T::x)> *) == 8), true, false)` | value | value | rejected | rejected | value | rejected | value | rejected |
| `Mf{(sizeof(V<decltype(T::x)> *) == 8)}.b` | value | value | expression | expression | value | expression `Xdttl2MfeqstPvLi8EE1b` | value | expression `Xdttl2MfeqstPvLi8EE1b` |
| `X1<F<int, decltype(T::x)>>::value == 8` | value | value | expression | expression | value | expression `XeqL_ZN2X1IiE5valueEELi8E` | value | expression `XeqL_ZN2X1IiE5valueEELi8E` |
| `bs<(sizeof(V<decltype(T::x)> *) == 8)>::value` | value | value | expression | expression | expression `Xsr2bsIXeqstPvLi8EEEE5value` | expression `Xsr2bsIXeqstPvLi8EEEE5value` | expression `Xsr2bsIXeqstPvLi8EEEE5value` | expression `Xsr2bsIXeqstPvLi8EEEE5value` |
| `((sizeof(V<decltype(T::x)> *) == 8), true)` | value | value | expression | expression | value | expression `XcmeqstPvLi8ELb1E` | value | expression `XcmeqstPvLi8ELb1E` |
| `sizeof((int[]){(sizeof(V<decltype(T::x)> *) == 8), 1}) == 8` | value | value | expression | expression | value | rejected | value | rejected |
| `(F<int, decltype(T::x)>){1} == 1` | value | value | expression | expression | value | rejected | value | rejected |
| `Big<F<int, decltype(T::x)>>` | value | value | expression | expression | value | value | value | value |
| `const_cast<const bool &>((const bool &)(sizeof(V<decltype(T::x)> *) == 8))` | value | value | expression | expression | value | expression `XccKbcvS7_eqstPvLi8E` | value | expression `XccKbcvS7_eqstPvLi8E` |
| `__builtin_constant_p((sizeof(V<decltype(T::x)> *) == 8))` | value | value | expression | expression | value | expression `XclL_Z20__builtin_constant_pEeqstPvLi8EE` | value | expression `XclL_Z20__builtin_constant_pEeqstPvLi8EE` |
| `sizeof(V<decltype(T::x)> *) == 8.0` | value | value | expression | expression | value | expression `XeqstPvLd4020000000000000E` | value | expression `XeqstPvLd4020000000000000E` |
| `_Generic(0, int: (sizeof(V<decltype(T::x)> *) == 8), default: false)` | value | value | rejected | rejected | value | rejected | value | rejected |
| `_Generic((F<int, decltype(T::x)>)0, int: true, default: false)` | value | value | rejected | rejected | value | rejected | value | rejected |
| `(__int128)sizeof(V<decltype(T::x)> *) == 8` | value | value | expression | expression | value | expression `XeqcvnstPvLi8E` | value | expression `XeqcvnstPvLi8E` |
| `[](bool b) { return b; }((sizeof(V<decltype(T::x)> *) == 8))` | rejected | rejected | expression | expression | value | expression `XclLNS4_UlbE0_EEeqstPvLi8E` | value | expression `XclLNS4_UlbE0_EEeqstPvLi8E` |
| `[] { return (sizeof(V<decltype(T::x)> *) == 8); }()` | expression | expression | expression | expression | value | value | value | value |
| `__is_lvalue_expr(arr[(sizeof(V<decltype(T::x)> *) == 8)])` | value | value | rejected | rejected | value | rejected | value | rejected |
| `mf.g((sizeof(V<decltype(T::x)> *) == 8))` | value | value | expression | expression | value | expression `XcldtL_ZL2mfE1geqstPvLi8EE` | value | expression `XcldtL_ZL2mfE1geqstPvLi8EE` |
| `(F<Mf, decltype(T::x)>){true}.b` | value | value | expression | expression | value | rejected | value | rejected |
| `noexcept(new char[sizeof(V<decltype(T::x)> *)]) \|\| true` | value | value | expression | expression | value | expression `Xoonxna_cELb1E` | value | expression `Xoonxna_cELb1E` |
| `noexcept(fp(sizeof(V<decltype(T::x)> *))) \|\| true` | value | value | expression | expression | value | expression `XoonxclL_Z2fpmEstPvELb1E` | value | expression `XoonxclL_Z2fpmEstPvELb1E` |
| `__builtin_offsetof(F<P, decltype(T::x)>, b) == 4` | value | value | rejected | rejected | value | value | value | value |
| `sizeof(V<decltype(T::x)> *) == Lit(8)` | value | value | expression | expression | value | expression `XeqstPvcv3LitLi8E` | value | expression `XeqstPvcv3LitLi8E` |
| `fp(sizeof(V<decltype(T::x)> *)) == 8` | value | value | expression | expression | value | expression `XeqclL_Z2fpmEstPvELi8E` | value | expression `XeqclL_Z2fpmEstPvELi8E` |
| `"ab" + sizeof(V<decltype(T::x)> *) != nullptr` | rejected | rejected | expression | expression | rejected | rejected | rejected | rejected |
| `reinterpret_cast<V<decltype(T::x)> *>(0) == nullptr` | rejected | rejected | expression | expression | rejected | rejected | rejected | rejected |
| `requires { requires (sizeof(V<decltype(T::x)> *) == 8); }` | crash | expression | rejected | rejected | expression `XrqQeqstPvLi8EE` | expression `XrqQeqstPvLi8EE` | expression `XrqQeqstPvLi8EE` | expression `XrqQeqstPvLi8EE` |
| `__is_rvalue_expr((sizeof(V<decltype(T::x)> *) == 8))` | value | value | rejected | rejected | value | rejected | value | rejected |
| `sizeof...(T) == 1` | value | value | value | value | value | value | value | value |
| `fn<sizeof(V<decltype(T::x)> *)>() == 8` | value | value | expression | expression | value | value | value | value |
| `Mf::h((sizeof(V<decltype(T::x)> *) == 8))` | value | value | expression | expression | value | expression `XclL_ZN2Mf1hIbEEbT_EeqstPvLi8EE` | value | expression `XclL_ZN2Mf1hIbEEbT_EeqstPvLi8EE` |
| `sizeof("ab") + sizeof(V<decltype(T::x)> *) == 11` | value | value | expression | expression | value | expression `XeqplLm3EstPvLi11E` | value | expression `XeqplLm3EstPvLi11E` |
| `arr[(sizeof(V<decltype(T::x)> *) == 8)] == 8` | value | value | expression | expression | value | expression `XeqixL_ZL3arrEeqstPvLi8ELi8E` | value | expression `XeqixL_ZL3arrEeqstPvLi8ELi8E` |
| `"ab"[sizeof(V<decltype(T::x)> *) - 8] == 97` | value | value | expression | expression | value | expression `XeqixLA3_KcEmistPvLi8ELi97E` | value | expression `XeqixLA3_KcEmistPvLi8ELi97E` |
| `noexcept(throw sizeof(V<decltype(T::x)> *)) == false` | value | value | expression | expression | value | expression `XeqnxtwstPvLb0E` | value | expression `XeqnxtwstPvLb0E` |
| `ft((sizeof(V<decltype(T::x)> *) == 8))` | value | value | expression | expression | value | expression `XclL_Z2ftIbEmT_EeqstPvLi8EE` | value | expression `XclL_Z2ftIbEmT_EeqstPvLi8EE` |
| `__is_same(F<int, decltype(T::x)>, int)` | value | value | rejected | rejected | expression `Xu9__is_sameiiE` | expression `Xu9__is_sameiiE` | value | expression `Xu9__is_sameiiE` |
| `sizeof(Ls<F<int, decltype(T::x)>>) == 1` | value | value | expression | expression | value | expression `Xeqst2LsIJiEELi1E` | value | expression `Xeqst2LsIJiEELi1E` |
| `__builtin_types_compatible_p(F<int, decltype(T::x)>, int)` | rejected | rejected | rejected | rejected | rejected | rejected | rejected | rejected |
| `vt<F<int, decltype(T::x)>> == 8` | value | value | expression | expression | value | expression `XeqL_Z2vtIiEELi8E` | value | expression `XeqL_Z2vtIiEELi8E` |
| `bv<(sizeof(V<decltype(T::x)> *) == 8)>` | value | value | expression | expression | rejected | rejected | rejected | rejected |
