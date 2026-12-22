# Probe programs

Every program below was parsed with a release build of the compiler at the
revision this design was written against, and compiled and run with clang 19
and clang 22. Nothing here runs a prototype of the design: the lines are what
the record says today.

Commands, for a probe `x`:

```
sed 's/\bNS\b/llvm/g'  x.cpp > x_pre.cpp      # before the edit: the candidate is found
sed 's/\bNS\b/moved/g' x.cpp > x_post.cpp     # after the edit: the calling function has moved, the candidate is not found
kiln++ -std=c++20 -fsyntax-only -fkiln-written-refs -fkiln-written-ref-keys -fkiln-dump-written-refs x_pre.cpp  > x_pre.out
kiln++ -std=c++20 -fsyntax-only -fkiln-written-refs -fkiln-written-ref-keys -fkiln-dump-written-refs x_post.cpp > x_post.out
sed 's/moved/llvm/g' x_post.out | diff x_pre.out -
clang++-19 -std=c++20 -w x_pre.cpp -o x && ./x; echo $?        # and x_post, and clang++-22
```

The edit in every pair is the same: a function that makes the call
`OS << C` moves from the namespace of the class `Value` to another namespace,
so the candidate `operator<<(raw_ostream &, const Value &)` is found by the
call before the edit and not after it. `DEDUCE-VALUE-CTOR` abbreviates the
key `deduce:…Value::Value(type-parameter-0-0) -> void template<…><unsigned char>#default1/e0`,
and `operator<<(...)` the candidate's parameter list. Lines that differ only in
a position such as `routes=qual(::->llvm@30:11)` against `@29:11` come from
the moved namespace block and carry no information.

Summary:

| probe | candidate before the edit | program result (clang 19 and 22) | one-sided keys | of them marked today |
|---|---|---|---|---|
| `base` | viable, not chosen |  pre=2 post=2 | 2 before, 0 after | 0 |
| `c11` | viable, not chosen |  pre=2 post=2 | 4 before, 0 after | 0 |
| `c11c` | viable, not chosen |  pre=2 post=2 | 4 before, 0 after | 0 |
| `c11d` | not viable |  pre=2 post=2 | 4 before, 0 after | 2 |
| `m1` | viable, not chosen |  pre=0 post=1 | 2 before, 0 after | 0 |
| `m2` | viable, not chosen |  pre=0 post=1 | 0 before, 0 after | 0 |
| `m3` | viable, not chosen |  pre=0 post=1 | 2 before, 0 after | 0 |
| `m9c` | viable, not chosen |  pre=0 post=1 | 2 before, 1 after | 0 |
| `m1d` | not viable |  pre=0 post=1 | 2 before, 0 after | 2 |
| `m1e` | not viable |  pre=0 post=1 | 2 before, 0 after | 2 |
| `f1` | not viable |  pre=12 post=2 | 4 before, 1 after | 4 |
| `em` | not viable |  pre=21 post=20 | 4 before, 0 after | 2 |

## base: the shape of the request: a viable candidate that is not chosen

The candidate is viable through the converting constructor template and loses to the member `operator<<(unsigned char)`. The program is the same on both sides. Nothing is marked: the candidate is viable.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
namespace json {
struct Value {
  template <class T, class = enable_if_t<is_small<T>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; return NS::json::quote(OS, (char)120); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=2
clang++-22 pre: exit=2
clang++-19 post: exit=2
clang++-22 post: exit=2
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 key=alias:llvm::enable_if_t@9:41<true, void>
< keys  key=alias:llvm::enable_if_t@9:41<true, void> rows=1 unaccounted=0 cert=1
< keys  key=alias:llvm::enable_if_t@9:41<true, void> place=written:operator@22:6
< keys  key=alias:llvm::enable_if_t@9:41<true, void> made=spec:9:81-9:85 type 'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< keys  key=partial:llvm::enable_if@8:27<true, void> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, void> place=subst:alias:llvm::enable_if_t@9:41<true, void>
```

## c11: the losing candidate instantiates variable templates

The condition of the losing constructor reads a variable template that reads another.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
template <class T> struct trait : enable_if<true, T> { static constexpr bool value = true; };
template <class T> using trait_t = typename enable_if<trait<T>::value, T>::type;
template <class T> inline constexpr bool inner_v = sizeof(trait_t<T>) > 0 && trait<T>::value;
template <class T> inline constexpr bool outer_v = inner_v<T> && sizeof(T) < 8;
namespace json {
struct Value {
  template <class T, class = enable_if_t<outer_v<T>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; return NS::json::quote(OS, (char)120); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=2
clang++-22 pre: exit=2
clang++-19 post: exit=2
clang++-22 post: exit=2
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 key=alias:llvm::enable_if_t@9:41<true, void>
< 12:65-12:70  expr  'value' -> llvm::trait<unsigned char>::value@11:78 spec=llvm::trait_t@12:26
< 12:65-12:70  expr  'value' -> llvm::trait<unsigned char>::value@11:78 key=alias:llvm::trait_t@12:26<unsigned char>
< 12:76-12:80  type  'type' -> llvm::enable_if<true, unsigned char>::type@8:54 spec=llvm::trait_t@12:26
< 12:76-12:80  type  'type' -> llvm::enable_if<true, unsigned char>::type@8:54 key=alias:llvm::trait_t@12:26<unsigned char>
< 13:88-13:93  expr  'value' -> llvm::trait<unsigned char>::value@11:78 spec=llvm::inner_v<unsigned char>@13:42
< 13:75-13:77  operator  '&&' -> (builtin) spec=llvm::inner_v<unsigned char>@13:42 how=builtin routes=none
< 14:63-14:65  operator  '&&' -> (builtin) spec=llvm::outer_v<unsigned char>@14:42 how=builtin routes=none
< keys  key=alias:llvm::enable_if_t@9:41<true, void> rows=1 unaccounted=0 cert=1
< keys  key=alias:llvm::enable_if_t@9:41<true, void> place=written:operator@26:6
< keys  key=alias:llvm::enable_if_t@9:41<true, void> made=spec:9:81-9:85 type 'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< keys  key=alias:llvm::trait_t@12:26<unsigned char> rows=2 unaccounted=0 cert=1
< keys  key=alias:llvm::trait_t@12:26<unsigned char> made=spec:12:65-12:70 expr 'value' -> llvm::trait<unsigned char>::value@11:78 spec=llvm::trait_t@12:26
< keys  key=alias:llvm::trait_t@12:26<unsigned char> made=spec:12:76-12:80 type 'type' -> llvm::enable_if<true, unsigned char>::type@8:54 spec=llvm::trait_t@12:26
< keys  key=alias:llvm::trait_t@12:26<unsigned char> place=unplaced reason=unswept:spec-replay
< keys  key=partial:llvm::enable_if@8:27<true, unsigned char> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, unsigned char> place=spec-entry:base@11:35 in=llvm::trait<unsigned char>@11:27
< keys  key=partial:llvm::enable_if@8:27<true, unsigned char> place=subst:alias:llvm::trait_t@12:26<unsigned char>
< keys  key=partial:llvm::enable_if@8:27<true, void> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, void> place=subst:alias:llvm::enable_if_t@9:41<true, void>
```

## c11c: the losing candidate's variable templates carry keys of their own

As `c11`, with a class template behind the inner variable template. The keys' places are inside specializations that only the losing candidate instantiates.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
template <bool B> struct bool_ { static constexpr bool value = B; };
template <class T> struct trait : bool_<(sizeof(T) == 1)> {};
template <class T> inline constexpr bool inner_v = trait<T>::value;
template <class T> inline constexpr bool outer_v = inner_v<T> && sizeof(T) < 8;
namespace json {
struct Value {
  template <class T, class = enable_if_t<outer_v<T>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; return NS::json::quote(OS, (char)120); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=2
clang++-22 pre: exit=2
clang++-19 post: exit=2
clang++-22 post: exit=2
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 key=alias:llvm::enable_if_t@9:41<true, void>
< 13:62-13:67  expr  'value' -> llvm::bool_<true>::value@11:56 spec=llvm::inner_v<unsigned char>@13:42 naming=llvm::trait<unsigned char>@12:27
< 13:62-13:67  expr  'value' -> llvm::bool_<true>::value@11:56 key=var-init:llvm::inner_v@13:42<unsigned char> naming=llvm::trait<unsigned char>@12:27
< 14:63-14:65  operator  '&&' -> (builtin) spec=llvm::outer_v<unsigned char>@14:42 how=builtin routes=none
< keys  key=alias:llvm::enable_if_t@9:41<true, void> rows=1 unaccounted=0 cert=1
< keys  key=alias:llvm::enable_if_t@9:41<true, void> place=written:operator@26:6
< keys  key=alias:llvm::enable_if_t@9:41<true, void> made=spec:9:81-9:85 type 'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< keys  key=base-clause:llvm::trait@12:27<unsigned char> rows=0 unaccounted=0 cert=1
< keys  key=base-clause:llvm::trait@12:27<unsigned char> place=spec-entry:nns@13:52 in=llvm::inner_v<unsigned char>@13:42
< keys  key=partial:llvm::enable_if@8:27<true, void> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, void> place=subst:alias:llvm::enable_if_t@9:41<true, void>
< keys  key=var-init:llvm::inner_v@13:42<unsigned char> rows=1 unaccounted=0 cert=1
< keys  key=var-init:llvm::inner_v@13:42<unsigned char> delegation=base-clause:llvm::trait@12:27<unsigned char>
< keys  key=var-init:llvm::inner_v@13:42<unsigned char> place=spec-entry:expr@14:52 in=llvm::outer_v<unsigned char>@14:42
```

## c11d: the same shape with a candidate that is not viable

The condition is false, so the candidate is discarded and today's marks apply. The keys formed inside the variable template's initializer stay unmarked.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
template <class T> struct trait : enable_if<true, T> { static constexpr bool value = true; };
template <class T> using trait_t = typename enable_if<trait<T>::value, T>::type;
template <class T> inline constexpr bool inner_v = sizeof(trait_t<T>) > 0 && trait<T>::value;
template <class T> inline constexpr bool outer_v = inner_v<T> && sizeof(T) < 8;
namespace json {
struct Value {
  template <class T, class = enable_if_t<!outer_v<T>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; return NS::json::quote(OS, (char)120); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=2
clang++-22 pre: exit=2
clang++-19 post: exit=2
clang++-22 post: exit=2
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> (unresolved) key=alias:llvm::enable_if_t@9:41<false, void> naming=llvm::enable_if<false>@7:42 failed
< 12:65-12:70  expr  'value' -> llvm::trait<unsigned char>::value@11:78 spec=llvm::trait_t@12:26
< 12:65-12:70  expr  'value' -> llvm::trait<unsigned char>::value@11:78 key=alias:llvm::trait_t@12:26<unsigned char>
< 12:76-12:80  type  'type' -> llvm::enable_if<true, unsigned char>::type@8:54 spec=llvm::trait_t@12:26
< 12:76-12:80  type  'type' -> llvm::enable_if<true, unsigned char>::type@8:54 key=alias:llvm::trait_t@12:26<unsigned char>
< 13:88-13:93  expr  'value' -> llvm::trait<unsigned char>::value@11:78 spec=llvm::inner_v<unsigned char>@13:42
< 13:75-13:77  operator  '&&' -> (builtin) spec=llvm::inner_v<unsigned char>@13:42 how=builtin routes=none
< 14:63-14:65  operator  '&&' -> (builtin) spec=llvm::outer_v<unsigned char>@14:42 how=builtin routes=none
< 17:42-17:43  operator  '!' -> (builtin) key=DEDUCE-VALUE-CTOR how=builtin routes=none failed
< keys  key=alias:llvm::enable_if_t@9:41<false, void> rows=1 unaccounted=0 failed cert=1
< keys  key=alias:llvm::enable_if_t@9:41<false, void> fail=sema_typename_nested_not_found_enable_if at=9:81
< keys  key=alias:llvm::enable_if_t@9:41<false, void> place=subst:DEDUCE-VALUE-CTOR
< keys  key=alias:llvm::enable_if_t@9:41<false, void> discarded-only=candidate:llvm::json::operator<<(...)@19:21 for=written:operator@26:6@26:6
< keys  key=alias:llvm::trait_t@12:26<unsigned char> rows=2 unaccounted=0 cert=1
< keys  key=alias:llvm::trait_t@12:26<unsigned char> made=spec:12:65-12:70 expr 'value' -> llvm::trait<unsigned char>::value@11:78 spec=llvm::trait_t@12:26
< keys  key=alias:llvm::trait_t@12:26<unsigned char> made=spec:12:76-12:80 type 'type' -> llvm::enable_if<true, unsigned char>::type@8:54 spec=llvm::trait_t@12:26
< keys  key=alias:llvm::trait_t@12:26<unsigned char> place=unplaced reason=unswept:spec-replay
< keys  key=DEDUCE-VALUE-CTOR rows=1 unaccounted=1 failed cert=0
< keys  key=DEDUCE-VALUE-CTOR fail=child child=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR delegation=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR place=written:operator@26:6
< keys  key=DEDUCE-VALUE-CTOR discarded-only=candidate:llvm::json::operator<<(...)@19:21 for=written:operator@26:6@26:6
< keys  key=DEDUCE-VALUE-CTOR unaccounted-misses=1
< keys  key=partial:llvm::enable_if@8:27<true, unsigned char> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, unsigned char> place=spec-entry:base@11:35 in=llvm::trait<unsigned char>@11:27
< keys  key=partial:llvm::enable_if@8:27<true, unsigned char> place=subst:alias:llvm::trait_t@12:26<unsigned char>
```

## m1: a viable losing candidate fixes the value of a variable template

`complete_v<Fwd>` is first instantiated for the losing candidate while `Fwd` is incomplete. `later()` reads it after `Fwd` is complete. Without the candidate its first instantiation is in `later()`. The record has no line that differs for `complete_v<Fwd>`.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
struct Fwd;
template <class T> inline constexpr bool complete_v = requires { sizeof(T); };
template <class T, class U> inline constexpr bool dep_ok = complete_v<U> || true;
namespace json {
struct Value {
  template <class T, class = enable_if_t<dep_ok<T, Fwd>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd { int i; }; }
namespace NS { namespace json {
int later() { return ::llvm::complete_v<::llvm::Fwd>; }
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; NS::json::quote(OS, (char)120); return NS::json::later(); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=0
clang++-22 pre: exit=0
clang++-19 post: exit=1
clang++-22 post: exit=1
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 key=alias:llvm::enable_if_t@9:41<true, void>
< 13:74-13:76  operator  '||' -> (builtin) spec=llvm::dep_ok<unsigned char, llvm::Fwd>@13:51 how=builtin routes=none
< 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
< 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
> 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
> 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
< keys  key=alias:llvm::enable_if_t@9:41<true, void> rows=1 unaccounted=0 cert=1
< keys  key=alias:llvm::enable_if_t@9:41<true, void> place=written:operator@25:6
< keys  key=alias:llvm::enable_if_t@9:41<true, void> made=spec:9:81-9:85 type 'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< keys  key=partial:llvm::enable_if@8:27<true, void> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, void> place=subst:alias:llvm::enable_if_t@9:41<true, void>
```

## m2: the same effect with no key formed for the candidate

The losing constructor names `complete_v<Fwd>` in a default template argument that needs no substitution key. The two records differ only by the name of the moved function.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
struct Fwd;
template <class T> inline constexpr bool complete_v = requires { sizeof(T); };
template <class T, class U> inline constexpr bool dep_ok = complete_v<U> || true;
namespace json {
struct Value {
  template <class T, class U = Fwd, bool B = complete_v<U>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd { int i; }; }
namespace NS { namespace json {
int later() { return ::llvm::complete_v<::llvm::Fwd>; }
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; NS::json::quote(OS, (char)120); return NS::json::later(); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=0
clang++-22 pre: exit=0
clang++-19 post: exit=1
clang++-22 post: exit=1
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
< 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
> 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
> 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
```

## m3: the same effect where every differing key is formed in the candidate's own deduction

The condition names `complete_v<U>` directly, with `U` defaulted to `Fwd`. The lines that differ are two keys formed in the deduction of the losing constructor, the row one of them makes, and one row of the constructor's specialization.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
struct Fwd;
template <class T> inline constexpr bool complete_v = requires { sizeof(T); };
namespace json {
struct Value {
  template <class T, class U = Fwd, class = enable_if_t<(complete_v<U> || sizeof(T) == 1)>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd { int i; }; }
namespace NS { namespace json {
int later() { return ::llvm::complete_v<::llvm::Fwd>; }
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; NS::json::quote(OS, (char)120); return NS::json::later(); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=0
clang++-22 pre: exit=0
clang++-19 post: exit=1
clang++-22 post: exit=1
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 key=alias:llvm::enable_if_t@9:41<true, void>
< 15:72-15:74  operator  '||' -> (builtin) spec=llvm::json::Value::Value<unsigned char, llvm::Fwd, void>@15:93 how=builtin routes=none
< 30:24-30:28  nns  'llvm' -> llvm@1:11 q=::30:22 in=llvm::json::later@30:5 routes=qual(::->llvm@29:11)
< 30:43-30:47  nns  'llvm' -> llvm@1:11 q=::30:41 in=llvm::json::later@30:5 routes=qual(::->llvm@29:11)
> 30:24-30:28  nns  'llvm' -> llvm@1:11 q=::30:22 in=llvm::json::later@30:5 routes=qual(::->llvm@28:11)
> 30:43-30:47  nns  'llvm' -> llvm@1:11 q=::30:41 in=llvm::json::later@30:5 routes=qual(::->llvm@28:11)
< keys  key=alias:llvm::enable_if_t@9:41<true, void> rows=1 unaccounted=0 cert=1
< keys  key=alias:llvm::enable_if_t@9:41<true, void> place=written:operator@24:6
< keys  key=alias:llvm::enable_if_t@9:41<true, void> made=spec:9:81-9:85 type 'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< keys  key=partial:llvm::enable_if@8:27<true, void> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, void> place=subst:alias:llvm::enable_if_t@9:41<true, void>
```

## m9c: the same effect through a partial specialization

Here the completeness test selects a partial specialization, and the record does differ in unmarked lines.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
struct Fwd;
template <class T, class = void> struct complete { static constexpr bool value = false; };
template <class T> struct complete<T, decltype(void(sizeof(T)))> { static constexpr bool value = true; };
template <class T> inline constexpr bool complete_v = complete<T>::value;
template <class T, class U> inline constexpr bool dep_ok = complete_v<U> || true;
namespace json {
struct Value {
  template <class T, class = enable_if_t<dep_ok<T, Fwd>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd { int i; }; }
namespace NS { namespace json {
int later() { return ::llvm::complete_v<::llvm::Fwd>; }
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; NS::json::quote(OS, (char)120); return NS::json::later(); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=0
clang++-22 pre: exit=0
clang++-19 post: exit=1
clang++-22 post: exit=1
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< 9:81-9:85  type  'type' -> llvm::enable_if<true>::type@8:54 key=alias:llvm::enable_if_t@9:41<true, void>
< 14:68-14:73  expr  'value' -> llvm::complete<llvm::Fwd>::value@12:74 spec=llvm::complete_v<llvm::Fwd>@14:42
> 14:68-14:73  expr  'value' -> llvm::complete<llvm::Fwd>::value@13:90 spec=llvm::complete_v<llvm::Fwd>@14:42
< 15:74-15:76  operator  '||' -> (builtin) spec=llvm::dep_ok<unsigned char, llvm::Fwd>@15:51 how=builtin routes=none
< 33:24-33:28  nns  'llvm' -> llvm@1:11 q=::33:22 in=llvm::json::later@33:5 routes=qual(::->llvm@32:11)
< 33:43-33:47  nns  'llvm' -> llvm@1:11 q=::33:41 in=llvm::json::later@33:5 routes=qual(::->llvm@32:11)
> 33:24-33:28  nns  'llvm' -> llvm@1:11 q=::33:22 in=llvm::json::later@33:5 routes=qual(::->llvm@31:11)
> 33:43-33:47  nns  'llvm' -> llvm@1:11 q=::33:41 in=llvm::json::later@33:5 routes=qual(::->llvm@31:11)
< keys  key=alias:llvm::enable_if_t@9:41<true, void> rows=1 unaccounted=0 cert=1
< keys  key=alias:llvm::enable_if_t@9:41<true, void> place=written:operator@27:6
< keys  key=alias:llvm::enable_if_t@9:41<true, void> made=spec:9:81-9:85 type 'type' -> llvm::enable_if<true>::type@8:54 spec=llvm::enable_if_t@9:41
< keys  key=partial:llvm::enable_if@8:27<true, void> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, void> place=subst:alias:llvm::enable_if_t@9:41<true, void>
> keys  key=partial:llvm::complete@13:27<llvm::Fwd, void> rows=0 unaccounted=0 cert=1
> keys  key=partial:llvm::complete@13:27<llvm::Fwd, void> place=spec-entry:nns@14:55 in=llvm::complete_v<llvm::Fwd>@14:42
> keys  key=partial:llvm::complete@13:27<llvm::Fwd, void> place=unplaced reason=unrecorded-selection
```

## m1d: the effect of `m1` with a candidate that is not viable

The condition is `complete_v<U> && false`.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
struct Fwd;
template <class T> inline constexpr bool complete_v = requires { sizeof(T); };
template <class T, class U> inline constexpr bool dep_ok = complete_v<U> && false;
namespace json {
struct Value {
  template <class T, class = enable_if_t<dep_ok<T, Fwd>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd { int i; }; }
namespace NS { namespace json {
int later() { return ::llvm::complete_v<::llvm::Fwd>; }
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; NS::json::quote(OS, (char)120); return NS::json::later(); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=0
clang++-22 pre: exit=0
clang++-19 post: exit=1
clang++-22 post: exit=1
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> (unresolved) key=alias:llvm::enable_if_t@9:41<false, void> naming=llvm::enable_if<false>@7:42 failed
< 13:74-13:76  operator  '&&' -> (builtin) spec=llvm::dep_ok<unsigned char, llvm::Fwd>@13:51 how=builtin routes=none
< 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
< 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
> 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
> 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
< keys  key=alias:llvm::enable_if_t@9:41<false, void> rows=1 unaccounted=0 failed cert=1
< keys  key=alias:llvm::enable_if_t@9:41<false, void> fail=sema_typename_nested_not_found_enable_if at=9:81
< keys  key=alias:llvm::enable_if_t@9:41<false, void> place=subst:DEDUCE-VALUE-CTOR
< keys  key=alias:llvm::enable_if_t@9:41<false, void> discarded-only=candidate:llvm::json::operator<<(...)@18:21 for=written:operator@25:6@25:6
< keys  key=DEDUCE-VALUE-CTOR rows=0 unaccounted=1 failed cert=0
< keys  key=DEDUCE-VALUE-CTOR fail=child child=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR delegation=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR place=written:operator@25:6
< keys  key=DEDUCE-VALUE-CTOR discarded-only=candidate:llvm::json::operator<<(...)@18:21 for=written:operator@25:6@25:6
< keys  key=DEDUCE-VALUE-CTOR unaccounted-misses=1
```

## m1e: the effect of `m1` where every differing line is marked today

The condition is `complete_v<U>` alone, false at the call. Every line that differs carries a `discarded-only=` mark or is a row made by a marked key.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
struct Fwd;
template <class T> inline constexpr bool complete_v = requires { sizeof(T); };
template <class T, class U> inline constexpr bool dep_ok = complete_v<U>;
namespace json {
struct Value {
  template <class T, class = enable_if_t<dep_ok<T, Fwd>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd { int i; }; }
namespace NS { namespace json {
int later() { return ::llvm::complete_v<::llvm::Fwd>; }
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; NS::json::quote(OS, (char)120); return NS::json::later(); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=0
clang++-22 pre: exit=0
clang++-19 post: exit=1
clang++-22 post: exit=1
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
< 9:81-9:85  type  'type' -> (unresolved) key=alias:llvm::enable_if_t@9:41<false, void> naming=llvm::enable_if<false>@7:42 failed
< 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
< 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@30:11)
> 31:24-31:28  nns  'llvm' -> llvm@1:11 q=::31:22 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
> 31:43-31:47  nns  'llvm' -> llvm@1:11 q=::31:41 in=llvm::json::later@31:5 routes=qual(::->llvm@29:11)
< keys  key=alias:llvm::enable_if_t@9:41<false, void> rows=1 unaccounted=0 failed cert=1
< keys  key=alias:llvm::enable_if_t@9:41<false, void> fail=sema_typename_nested_not_found_enable_if at=9:81
< keys  key=alias:llvm::enable_if_t@9:41<false, void> place=subst:DEDUCE-VALUE-CTOR
< keys  key=alias:llvm::enable_if_t@9:41<false, void> discarded-only=candidate:llvm::json::operator<<(...)@18:21 for=written:operator@25:6@25:6
< keys  key=DEDUCE-VALUE-CTOR rows=0 unaccounted=1 failed cert=0
< keys  key=DEDUCE-VALUE-CTOR fail=child child=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR delegation=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR place=written:operator@25:6
< keys  key=DEDUCE-VALUE-CTOR discarded-only=candidate:llvm::json::operator<<(...)@18:21 for=written:operator@25:6@25:6
< keys  key=DEDUCE-VALUE-CTOR unaccounted-misses=1
```

## f1: a friend defined by a class that only a discarded candidate instantiates

`Writer<0, 7>` is instantiated only for the discarded candidate and defines the friend `flag(Flag<0>)`. The later call `seen<0>(0)` depends on that definition.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
template <int N> struct Flag { friend constexpr int flag(Flag<N>); };
template <int N, int M> struct Writer : enable_if<true, char[M]> { friend constexpr int flag(Flag<N>) { return M; } static constexpr bool ok = true; };
template <int N, int = flag(Flag<N>{})> constexpr int seen(int) { return 1; }
template <int N> constexpr int seen(...) { return 0; }
namespace json {
struct Value {
  template <class T, class = enable_if_t<!Writer<sizeof(T) - 1, 7>::ok>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last + 10 * ::llvm::seen<0>(0);
}
} // namespace json
} // namespace NS
int main() { ::llvm::raw_ostream OS; return NS::json::quote(OS, (char)120); }
```

Results (exit status of the linked program; kiln parses with rc=0 on both sides):

```
clang++-19 pre: exit=12
clang++-22 pre: exit=12
clang++-19 post: exit=2
clang++-22 post: exit=2
```

Record lines that differ (`<` only before the edit, `>` only after), without the lines that differ only by the name of the enclosing function:

```
> f1_post.cpp:11:53: warning: inline function 'llvm::flag' is not defined [-Wundefined-inline]
>    11 | template <int N> struct Flag { friend constexpr int flag(Flag<N>); };
>       |                                                     ^
> f1_post.cpp:13:24: note: used here
>    13 | template <int N, int = flag(Flag<N>{})> constexpr int seen(int) { return 1; }
>       |                        ^
> 1 warning generated.
< 9:81-9:85  type  'type' -> (unresolved) key=alias:llvm::enable_if_t@9:41<false, void> naming=llvm::enable_if<false>@7:42 failed
< 13:24-13:28  expr  'flag' -> llvm::flag@11:53 spec=llvm::seen<0, 7>@13:55 how=adl adl-ns=llvm@1:11 adl-cls=llvm::Flag@11:25 adl-bring=llvm@1:11<-llvm::Flag@11:25 routes=adl-friend(llvm::Flag@11:25->llvm::flag@11:53)
> 13:24-13:28  expr  'flag' -> llvm::flag@11:53 key=deduce:llvm::seen(int) -> int template<(int)value-parameter-0-0, (int)value-parameter-0-1><0>#default1/e1 how=adl adl-ns=llvm@1:11 adl-cls=llvm::Flag@11:25 adl-bring=llvm@1:11<-llvm::
< 17:69-17:71  expr  'ok' -> llvm::Writer<0, 7>::ok@12:139 key=DEDUCE-VALUE-CTOR failed
< 17:42-17:43  operator  '!' -> (builtin) key=DEDUCE-VALUE-CTOR how=builtin routes=none failed
< keys  key=alias:llvm::enable_if_t@9:41<false, void> rows=1 unaccounted=0 failed cert=1
< keys  key=alias:llvm::enable_if_t@9:41<false, void> fail=sema_typename_nested_not_found_enable_if at=9:81
< keys  key=alias:llvm::enable_if_t@9:41<false, void> place=subst:DEDUCE-VALUE-CTOR
< keys  key=alias:llvm::enable_if_t@9:41<false, void> discarded-only=candidate:llvm::json::operator<<(...)@19:21 for=written:operator@26:6@26:6
< keys  key=base-clause:llvm::Writer@12:32<0, 7> rows=0 unaccounted=0 cert=1
< keys  key=base-clause:llvm::Writer@12:32<0, 7> place=subst:DEDUCE-VALUE-CTOR
< keys  key=base-clause:llvm::Writer@12:32<0, 7> discarded-only=candidate:llvm::json::operator<<(...)@19:21 for=written:operator@26:6@26:6
< keys  key=DEDUCE-VALUE-CTOR rows=2 unaccounted=0 failed cert=1
< keys  key=DEDUCE-VALUE-CTOR fail=child child=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR delegation=alias:llvm::enable_if_t@9:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR place=written:operator@26:6
< keys  key=DEDUCE-VALUE-CTOR discarded-only=candidate:llvm::json::operator<<(...)@19:21 for=written:operator@26:6@26:6
< keys  key=partial:llvm::enable_if@8:27<true, char[7]> rows=0 unaccounted=0 cert=1
< keys  key=partial:llvm::enable_if@8:27<true, char[7]> place=spec-entry:base@12:41 in=llvm::Writer<0, 7>@12:32
< keys  key=partial:llvm::enable_if@8:27<true, char[7]> discarded-only=candidate:llvm::json::operator<<(...)@19:21 for=written:operator@26:6@26:6
< keys  key=partial:llvm::enable_if@8:27<true, char[7]> place=unplaced reason=unrecorded-selection
> keys  key=deduce:llvm::seen(int) -> int template<(int)value-parameter-0-0, (int)value-parameter-0-1><0>#default1/e1 rows=1 unaccounted=0 failed cert=1
> keys  key=deduce:llvm::seen(int) -> int template<(int)value-parameter-0-0, (int)value-parameter-0-1><0>#default1/e1 fail=sema_expr_not_cce
> keys  key=deduce:llvm::seen(int) -> int template<(int)value-parameter-0-0, (int)value-parameter-0-1><0>#default1/e1 place=written:expr@27:33
> keys  key=deduce:llvm::seen(int) -> int template<(int)value-parameter-0-0, (int)value-parameter-0-1><0>#default1/e1 discarded-only=candidate:llvm::seen(int) -> int template<(int)value-parameter-0-0, (int)value-parameter-0-1>@13:55 fo
```

## em: a discarded candidate causes a definition with a dynamic initializer to be emitted

The discarded candidate's condition odr-uses `reg_v<unsigned char>`, whose initializer has a side effect at program start. Here the two sides are made with `NS2` = `lib` (before) and `moved` (after); `NS` is `lib` on both.

```cpp
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
int counter = 0;
struct Reg { Reg(int) { ++counter; } };
constexpr bool touch(const Reg &) { return false; }
template <class T> inline Reg reg_v = Reg(enable_if_t<(sizeof(T) > 0), int>());
struct OS { int last = 0; OS &operator<<(unsigned char) { last = 2; return *this; } };
namespace NS {
struct Value { template <class T, class = enable_if_t<touch(reg_v<T>)>> Value(T) {} };
inline OS &operator<<(OS &o, const Value &) { o.last = 3; return o; }
}
namespace NS2 { int quote(OS &o, unsigned char c) { o << c; return o.last; }
}
int main() { OS o; return NS2::quote(o, 'x') * 10 + counter; }
```

```
clang++-19 pre: exit=21
clang++-22 pre: exit=21
clang++-19 post: exit=20
clang++-22 post: exit=20
```

```
< 3:81-3:85  type  'type' -> enable_if<true, int>::type@2:54 spec=enable_if_t@3:41
< 3:81-3:85  type  'type' -> (unresolved) key=alias:enable_if_t@3:41<false, void> naming=enable_if<false>@1:42 failed
< 3:81-3:85  type  'type' -> enable_if<true, int>::type@2:54 key=alias:enable_if_t@3:41<true, int>
< 10:55-10:60  expr  'touch' -> touch@6:16 key=DEDUCE-VALUE-CTOR how=both adl-ns=:: adl-cls=Reg@5:8 adl-bring=::<-Reg@5:8 routes=ord(::->touch@6:16),adl-ns(::->touch@6:16) failed
< keys  key=alias:enable_if_t@3:41<false, void> rows=1 unaccounted=0 failed cert=1
< keys  key=alias:enable_if_t@3:41<false, void> fail=sema_typename_nested_not_found_enable_if at=3:81
< keys  key=alias:enable_if_t@3:41<false, void> place=subst:DEDUCE-VALUE-CTOR
< keys  key=alias:enable_if_t@3:41<false, void> discarded-only=candidate:lib::operator<<(...)@11:12 for=written:operator@13:55@13:55
< keys  key=alias:enable_if_t@3:41<true, int> rows=1 unaccounted=0 cert=1
< keys  key=alias:enable_if_t@3:41<true, int> made=spec:3:81-3:85 type 'type' -> enable_if<true, int>::type@2:54 spec=enable_if_t@3:41
< keys  key=alias:enable_if_t@3:41<true, int> place=unplaced reason=unswept:spec-replay
< keys  key=DEDUCE-VALUE-CTOR rows=1 unaccounted=1 failed cert=0
< keys  key=DEDUCE-VALUE-CTOR fail=child child=alias:enable_if_t@3:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR delegation=alias:enable_if_t@3:41<false, void>
< keys  key=DEDUCE-VALUE-CTOR place=written:operator@13:55
< keys  key=DEDUCE-VALUE-CTOR discarded-only=candidate:lib::operator<<(...)@11:12 for=written:operator@13:55@13:55
< keys  key=DEDUCE-VALUE-CTOR unaccounted-misses=1
< keys  key=partial:enable_if@2:27<true, int> rows=0 unaccounted=0 cert=1
< keys  key=partial:enable_if@2:27<true, int> place=subst:alias:enable_if_t@3:41<true, int>
```

## t1: candidates that lose by a tie-breaker, and a reversed operator candidate

One file; the edit removes the two lines commented `loser by`. Command: the dump command above on each file; the lines are every `keys` line of each dump.

```cpp
template <class T> concept C1 = sizeof(T) > 0;
template <class T> concept C2 = C1<T> && sizeof(T) < 64;
namespace lib {
struct X {};
template <class T> int f(T) { return 1; }          // loser by partial ordering
template <class T> int f(T *) { return 2; }
template <C1 T> int g(T) { return 1; }             // loser by subsumption
template <C2 T> int g(T) { return 2; }
struct W { friend bool operator==(const W &, int) { return true; } };  // reversed form loses
}
int use(lib::X *p, lib::X x, lib::W w) { return f(p) + g(x) + (w == 1); }
```

Before the edit:

```
keys  key=sat:C2@2:28<lib::X> rows=0 unaccounted=0 cert=1
keys  key=sat:C2@2:28<lib::X> place=subst:sat:lib::g@8:21<lib::X>
keys  key=sat:lib::g@7:21<lib::X> rows=0 unaccounted=0 cert=1
keys  key=sat:lib::g@7:21<lib::X> place=written:expr@11:56
keys  key=sat:lib::g@8:21<lib::X> rows=0 unaccounted=0 cert=1
keys  key=sat:lib::g@8:21<lib::X> delegation=sat:C2@2:28<lib::X>
keys  key=sat:lib::g@8:21<lib::X> place=written:expr@11:56
```

After the edit:

```
keys  key=sat:C2@2:28<lib::X> rows=0 unaccounted=0 cert=1
keys  key=sat:C2@2:28<lib::X> place=subst:sat:lib::g@6:21<lib::X>
keys  key=sat:lib::g@6:21<lib::X> rows=0 unaccounted=0 cert=1
keys  key=sat:lib::g@6:21<lib::X> delegation=sat:C2@2:28<lib::X>
keys  key=sat:lib::g@6:21<lib::X> place=written:expr@9:56
```

The candidate that loses by partial ordering (`f(T)`) and the reversed `operator==` leave no key. The candidate that loses by subsumption leaves the one-sided key `sat:lib::g@7:21<lib::X>`, placed at the call, unmarked.

## mk: every key that produces a shared template-keyed row lists it

```cpp
template <class T> struct wrap { using type = T; };
template <class T, class U> using id_t = typename wrap<U>::type;
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct V { template <class T, class = enable_if_t<sizeof(id_t<T, int>) == 1>> V(T) {} };
void f(V); void f(long);
void g() { f(1L); }
id_t<char, int> a;
```

```
2:60-2:64  type  'type' -> wrap<int>::type@1:40 spec=id_t@2:35
keys  key=alias:id_t@2:35<char, int> rows=1 unaccounted=0 cert=1
keys  key=alias:id_t@2:35<char, int> place=written:template@9:1
keys  key=alias:id_t@2:35<char, int> made=spec:2:60-2:64 type 'type' -> wrap<int>::type@1:40 spec=id_t@2:35
keys  key=alias:id_t@2:35<long, int> rows=1 unaccounted=0 cert=1
keys  key=alias:id_t@2:35<long, int> place=subst:DEDUCE-V-CTOR
keys  key=alias:id_t@2:35<long, int> made=spec:2:60-2:64 type 'type' -> wrap<int>::type@1:40 spec=id_t@2:35
keys  key=alias:id_t@2:35<long, int> discarded-only=candidate:f(V)@7:6 for=written:expr@8:12@8:12
keys  key=alias:id_t@2:35<type-parameter-0-0, int> rows=1 unaccounted=0 cert=1
keys  key=alias:id_t@2:35<type-parameter-0-0, int> place=written:template@6:58
keys  key=alias:id_t@2:35<type-parameter-0-0, int> made=spec:2:60-2:64 type 'type' -> wrap<int>::type@1:40 spec=id_t@2:35
keys  key=DEDUCE-V-CTOR delegation=alias:id_t@2:35<long, int>
```

The row `2:60-2:64 … spec=id_t@2:35` is produced by three substitutions, and each of the three keys has a `made=` line for it, the key formed only for the discarded candidate `f(V)` among them.

## memo: which results are fixed at first formation

Command: `kiln++ -std=c++20 -fsyntax-only memo.cpp`, and the same with clang 19 and clang 22. The value in `show<…>` encodes, as four decimal digits, whether `Fwd` was seen complete through an alias template, a concept, a variable template and a class template's base clause.

```cpp
template <bool B> struct bool_ { static constexpr bool value = B; };
struct Fwd;
template <class T> using A = bool_<requires { sizeof(T); }>;
template <class T> concept Complete = requires { sizeof(T); };
template <class T> inline constexpr bool cv = requires { sizeof(T); };
template <class T> struct S : bool_<requires { sizeof(T); }> {};
constexpr bool a1 = A<Fwd>::value, c1 = Complete<Fwd>, v1 = cv<Fwd>, s1 = S<Fwd>::value;
struct Fwd { int i; };
constexpr bool a2 = A<Fwd>::value, c2 = Complete<Fwd>, v2 = cv<Fwd>, s2 = S<Fwd>::value;
int r[] = { a1, c1, v1, s1, a2, c2, v2, s2 };
template <int N> struct show;
show<a1 * 1000 + c1 * 100 + v1 * 10 + s1> x1;
show<a2 * 1000 + c2 * 100 + v2 * 10 + s2> x2;
```

```
kiln:
  memo.cpp:12:43: error: implicit instantiation of undefined template 'show<0>'
  memo.cpp:13:43: error: implicit instantiation of undefined template 'show<0>'
clang++-19:
  memo.cpp:12:43: error: implicit instantiation of undefined template 'show<0>'
  memo.cpp:13:43: error: implicit instantiation of undefined template 'show<1000>'
clang++-22:
  memo.cpp:12:43: error: implicit instantiation of undefined template 'show<0>'
  memo.cpp:13:43: error: implicit instantiation of undefined template 'show<1000>'
```

All three keep the first result of the concept, the variable template and the class. Clang substitutes the alias template again after `Fwd` is complete (`show<1000>`); kiln's second result is `show<0>`. That difference between kiln and clang is recorded here as an observation and is not part of this design.

## real: a unit that includes a large library header

The same edit on a unit that includes LLVM 19's `llvm/Support/JSON.h` (libstdc++ headers), parsed as C++17. Command: the dump command with `-std=c++17 -I<llvm-19 include directory>`. Each parse takes about 1.1 s and each dump has about 173 000 lines.

```cpp
#include "llvm/Support/JSON.h"
#include "llvm/Support/raw_ostream.h"
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return 0;
}
} // namespace json
} // namespace NS
```

```
keys before the edit: 3488; after: 3472
lines only before: 119; lines only after: 1
keys only before: 16; of them marked discarded-only today: 5
```

The keys present only before the edit, by kind and template:

```
base-clause:std::__and_<pack<std::is_arithmetic<unsigned char>, std::__not_<std::is_signed<unsigned char>>>...>
base-clause:std::__is_signed_helper<unsigned char, true>
base-clause:std::__not_<std::is_signed<unsigned char>>
base-clause:std::__or_<pack<std::is_integral<unsigned char>, std::is_floating_point<unsigned char>>...>
base-clause:std::is_arithmetic<unsigned char>
base-clause:std::is_signed<unsigned char>
base-clause:std::is_unsigned<unsigned char>
deduce:llvm::json::Value::Value(const type-parameter-0-0 &) …#default1/e0
deduce:llvm::json::Value::Value(type-parameter-0-0) …#default1/e0
deduce:llvm::json::Value::Value(type-parameter-0-0) …#default1/e0
deduce:llvm::json::Value::Value(type-parameter-0-0) …#default1/e0
deduce:std::__detail::__or_fn(int) …#signature/e2
default:std::__is_signed_helper<unsigned char>#1
partial:std::__is_signed_helper<unsigned char, true>
var-init:std::is_floating_point_v<unsigned char>
var-init:std::is_unsigned_v<unsigned char>
```

The five marked today (the roots are the inner constructor candidates and one candidate inside a library trait):

```
discarded-only=candidate:llvm::json::Value::Value(const type-parameter-0-0 &) …@JSON.h:370:3 for=written:operator@7:6@?
discarded-only=candidate:llvm::json::Value::Value(type-parameter-0-0) …@JSON.h:340:3 for=written:operator@7:6@?
discarded-only=candidate:llvm::json::Value::Value(type-parameter-0-0) …@JSON.h:362:3 for=written:operator@7:6@?
discarded-only=candidate:llvm::json::Value::Value(type-parameter-0-0) …@JSON.h:346:3 for=written:operator@7:6@?
discarded-only=candidate:std::__detail::__or_fn(int) …@type_traits:175:12 for=spec:expr@type_traits:194:26 in=std::__or_<std::is_integral<unsigned char>, std::is_floating_point<unsigned ch
```

Keys present on both sides that have a place only before the edit:

```
alias:std::__bool_constant<false> place=subst:base-clause:std::__is_signed_helper@type_traits:941:12<unsigned char, true>
alias:std::__bool_constant<true> place=subst:base-clause:std::__not_@type_traits:203:12<std::is_signed<unsigned char>>
alias:std::__enable_if_t<false, void> place=subst:deduce:std::__detail::__or_fn(int) -> std::integral_constant<bool, false> template<type-parameter-0-0[pack]><pack<std::is_integral<unsigned char>, std
alias:std::__enable_if_t<true, void> place=spec:expr@type_traits:199:26 in=std::__and_<std::is_arithmetic<unsigned char>, std::__not_<std::is_signed<unsigned char>>>@type_traits:198:12
alias:std::enable_if_t<false, void> place=subst:deduce:…Value::Value(…)#default1/e0
alias:std::enable_if_t<false, void> place=subst:deduce:…Value::Value(…)#default1/e0
alias:std::enable_if_t<false, void> place=subst:deduce:…Value::Value(…)#default1/e0
alias:std::enable_if_t<true, void> place=written:operator@7:6
var-init:std::is_integral_v<unsigned char> place=spec-entry:expr@JSON.h:80:10 in=llvm::json::is_uint_64_bit_v<unsigned char>@JSON.h:79:16
var-init:std::is_integral_v<unsigned char> place=written:operator@7:6
```

Rows of specializations present only before the edit, by specialization:

```
      2  spec=llvm::json::Value::Value<unsigned char, void, void, void>
      2  spec=llvm::json::is_uint_64_bit_v<unsigned char>
      1  spec=std::__and_<std::is_arithmetic<unsigned char>, std::__not_<std::is_signed<unsigned char>>>
      2  spec=std::__detail::__and_fn<std::is_arithmetic<unsigned char>, std::__not_<std::is_signed<unsigned char>>>
      1  spec=std::__is_signed_helper
      5  spec=std::__is_signed_helper<unsigned char>
      1  spec=std::__not_<std::is_signed<unsigned char>>
      1  spec=std::__or_<std::is_integral<unsigned char>, std::is_floating_point<unsigned char>>
      1  spec=std::is_arithmetic<unsigned char>
      1  spec=std::is_floating_point<unsigned char>
      1  spec=std::is_floating_point_v<unsigned char>
      1  spec=std::is_signed<unsigned char>
      1  spec=std::is_unsigned<unsigned char>
      1  spec=std::is_unsigned_v<unsigned char>
```

Where the one key above that is a variable template initializer and is on both sides is placed, before the edit and after:

```
before: keys  key=var-init:std::is_integral_v@type_traits:3256:25<unsigned char> place=spec-entry:expr@JSON.h:80:10 in=llvm::json::is_uint_64_bit_v<unsigned char>@JSON.h:79:16
before: keys  key=var-init:std::is_integral_v@type_traits:3256:25<unsigned char> place=written:expr@SwapByteOrder.h:31:80
before: keys  key=var-init:std::is_integral_v@type_traits:3256:25<unsigned char> place=written:operator@7:6
after:  keys  key=var-init:std::is_integral_v@type_traits:3256:25<unsigned char> place=written:expr@SwapByteOrder.h:31:80
```

No key of either dump is unplaced for a constant-evaluation reason:

```
    293 reason=class-definition
    201 reason=unrecorded-selection
      6 reason=unswept:hook
     96 reason=unswept:spec-replay
      3 reason=unswept:type-head
```

## amb: a viable candidate of a selection that does not complete

The edit removes the line commented `candidate that the edit removes`. With both candidates the call in the requirement is ambiguous and the concept is not satisfied; without the template it is satisfied.

```cpp
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
namespace lib {
struct Base {};
struct X : Base {};
template <class T, class = enable_if_t<sizeof(T) == 1>> int f(T, long);  // candidate that the edit removes
int f(Base, int);
}
template <class T> concept callable = requires(T t) { f(t, 0); };
int main() { return callable<lib::X>; }
```

```
clang++-19 pre: exit=0
clang++-22 pre: exit=0
clang++-19 post: exit=1
clang++-22 post: exit=1
```

Every `keys` line before the edit:

```
keys  key=alias:enable_if_t@3:41<true, void> rows=1 unaccounted=0 cert=1
keys  key=alias:enable_if_t@3:41<true, void> place=subst:sat:callable@10:28<lib::X>
keys  key=alias:enable_if_t@3:41<true, void> made=spec:3:81-3:85 type 'type' -> enable_if<true>::type@2:54 spec=enable_if_t@3:41
keys  key=partial:enable_if@2:27<true, void> rows=0 unaccounted=0 cert=1
keys  key=partial:enable_if@2:27<true, void> place=subst:alias:enable_if_t@3:41<true, void>
keys  key=sat:callable@10:28<lib::X> rows=1 unaccounted=0 unsatisfied cert=1
keys  key=sat:callable@10:28<lib::X> delegation=alias:enable_if_t@3:41<true, void>
keys  key=sat:callable@10:28<lib::X> place=written:concept@11:21
```

and after it:

```
keys  key=sat:callable@9:28<lib::X> rows=1 unaccounted=0 cert=1
keys  key=sat:callable@9:28<lib::X> place=written:concept@10:21
keys  key=sat:callable@9:28<lib::X> made=spec:9:55-9:56 expr 'f' -> lib::f@7:5 spec=callable@9:28 how=adl adl-ns=lib@4:11 adl-cls=lib::X@6:8,lib::Base@5:8 adl-bring=lib@4:11<-lib::X@6:8,lib::Base@5:8 
keys  key=sat:callable@9:28<lib::X> made=tokenless:9:57  builtin-conversion -> (builtin) in=callable@9:28 spec=callable@9:28 how=builtin
```

The keys `alias:enable_if_t@3:41<true, void>` and `partial:enable_if@2:27<true, void>` are formed for a viable candidate that the selection did not choose, and the selection chose nothing.

# Round 2

Programs added for revision 2 of the design. The compiler binary, the edit
and the commands are those of the first part of this file, with these
additions:

```
g++ -std=c++20 -w x_pre.cpp -o x && ./x; echo $?                      # a third compiler
kiln++ -std=c++20 -w x_pre.cpp -o x && ./x; echo $?                   # the program as kiln builds it
clang++-19 -std=c++20 -w -c x_pre.cpp -o x.o && nm -C x.o            # symbols; the same with clang++-22, g++ and kiln++
```

**Skipping one trial with today's binary.** The two-pass check of §18.14.14
has two switches: `-fkiln-discard-trials-log=<file>` writes one line per
trial identity, `D|…` for a discarded trial and `V|…` for a viable one, and
`-fkiln-discard-trials-skip=<file>` skips every trial that the file lists as
`D|` and not as `V|`. A file written by hand that holds the line of one
viable trial with `V|` changed to `D|` therefore compiles the unit without
that trial:

```
kiln++ <flags> -fsyntax-only -fkiln-written-refs -fkiln-written-ref-keys -fkiln-discard-trials-log=x.trials x_pre.cpp
grep '^V|.*json::operator<<' x.trials | sed 's/^V|/D|/' > x.skip
kiln++ <flags> -fkiln-written-refs -fkiln-written-ref-keys -fkiln-discard-trials-skip=x.skip -c x_pre.cpp -o x.skipped.o
kiln++ <flags> -fkiln-written-refs -fkiln-written-ref-keys -c x_pre.cpp -o x.o ; cmp x.o x.skipped.o
```

The identity holds source positions, so the log has to be made with the same
macro definitions as the run that skips.

## h1: a friend declaration changes a definition that nothing refers to

The class `Writer<7>` is instantiated only for the losing candidate. Its friend declaration makes `g` inline; `g` is defined after the call, without `inline`.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct X {};
template <int M> struct Writer { friend inline int g(X); static constexpr bool ok = true; };
namespace json {
struct Value {
  template <class T, class = enable_if_t<Writer<sizeof(T) + 6>::ok>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} // namespace json
} // namespace NS
namespace llvm { int g(X) { return 5; } }
int main() { ::llvm::raw_ostream OS; return NS::json::quote(OS, (char)120); }
```

Symbols for `g` in the object, exit status of the program, before / after the edit:

| compiler | symbol before | symbol after | exit before | exit after |
|---|---|---|---|---|
| clang++-19 | none | T llvm::g(llvm::X) | exit 2 | exit 2 |
| clang++-22 | none | T llvm::g(llvm::X) | exit 2 | exit 2 |
| g++ | none | T llvm::g(llvm::X) | exit 2 | exit 2 |
| kiln++ | none | T llvm::g(llvm::X) | exit 2 | exit 2 |

Kiln's record today: 2 keys before the edit only, 0 marked. The class has no key (no base clause); the only line that names it is

```
< 14:65-14:67  expr  'ok' -> llvm::Writer<7>::ok@11:80 spec=llvm::json::Value::Value<unsigned char, void>@14:70
```

### Variants of h1

Each replaces the friend declaration, and where stated the later definition. `h1i` is `h1` with a candidate that is not viable.

| probe | in the class | after the call | clang 19 before / after | clang 22 | g++ | kiln |
|---|---|---|---|---|---|---|
| `h1b` | `friend int g(X);` | `constexpr int g(X) { return 5; }` | error / exit 2 | error / exit 2 | error / exit 2 | error / exit 2 |
| `h1c` | `friend int g(X, int = 3) { return 1; }  (and a template g declared before)` | `a call g(llvm::X()) at global scope` | exit 27 / exit 27 | exit 27 / exit 27 | exit 27 / exit 27 | exit 27 / exit 27 |
| `h1d` | `friend __attribute__((weak)) int g(X);` | `int g(X) { return 5; }` | W llvm::g(llvm::X) / T llvm::g(llvm::X) | W llvm::g(llvm::X) / T llvm::g(llvm::X) | W llvm::g(llvm::X) / T llvm::g(llvm::X) | W llvm::g(llvm::X) / T llvm::g(llvm::X) |
| `h1e` | `friend __attribute__((used)) int g(X) { return 5; }` | `(nothing)` | none / none | none / none | none / none | none / none |
| `h1g` | `friend struct Inj;` | `struct Inj { int v = 4; }; int h(Inj i) { return i.v; }` | T llvm::h(llvm::Inj) / T llvm::h(llvm::Inj) | T llvm::h(llvm::Inj) / T llvm::h(llvm::Inj) | T llvm::h(llvm::Inj) / T llvm::h(llvm::Inj) | T llvm::h(llvm::Inj) / T llvm::h(llvm::Inj) |
| `h1h` | `friend int g(X);` | `int llvm::g(llvm::X) { return 5; }  (at global scope)` | exit 2 / error | exit 2 / error | exit 2 / error | exit 2 / error |
| `h1i` | `friend inline int g(X);  (candidate not viable)` | `int g(X) { return 5; }` | none / T llvm::g(llvm::X) | none / T llvm::g(llvm::X) | none / T llvm::g(llvm::X) | none / T llvm::g(llvm::X) |
| `h1j` | `friend inline int g(X);  (g declared before the class template)` | `int g(X) { return 5; }` | T llvm::g(llvm::X) / T llvm::g(llvm::X) | T llvm::g(llvm::X) / T llvm::g(llvm::X) | none / T llvm::g(llvm::X) | none / none |

Cells are `exit N`, `error` (does not compile) or the symbol lines of `nm -C` for `g` and `h`.

`h1i`, kiln's record today: every key line that differs belongs to one of two keys, and both carry a mark:

```
< keys  key=alias:llvm::enable_if_t@9:41<false, void> discarded-only=candidate:llvm::json::operator<<(...)@15:21 for=written:operator@22:6@22:6
< keys  key=DEDUCE-VALUE-CTOR#default1/e0 discarded-only=candidate:llvm::json::operator<<(...)@15:21 for=written:operator@22:6@22:6
```

## h2a, h2ad, h2b, h2bd: a class fixed at its first instantiation

`h2a`: the losing candidate is the first to instantiate `Probe<Fwd>`, while `Fwd` is incomplete; `Fwd` is completed after the call and live code reads the enumerator. `h2b`: the class looks a function up at its point of instantiation, and a function with internal linkage is declared after the call. `h2ad` and `h2bd` are the same with a candidate that is not viable (`&&` for `||` in the condition).

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct Fwd;
template <class T> struct Probe { enum { v = requires { sizeof(T); } }; };
namespace json {
struct Value {
  template <class T, class U = Fwd, class = enable_if_t<(Probe<U>::v || sizeof(T) == 1)>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd { int i; }; }
namespace NS { namespace json { int later() { return ::llvm::Probe<::llvm::Fwd>::v; } } }
int main() { ::llvm::raw_ostream OS; int q = NS::json::quote(OS, (char)120); return NS::json::later(); }
```

The lines of `h2b` that differ from `h2a`:

```cpp
struct Fwd {};
int pickf(...);
template <class T> struct Pk { enum { v = sizeof(pickf(T())) == 1 }; };
  template <class T, class U = Fwd, class = enable_if_t<(Pk<U>::v || sizeof(T) == 1)>> Value(T) {}
namespace llvm { static char pickf(Fwd); }
namespace NS { namespace json { int later() { return ::llvm::Pk<::llvm::Fwd>::v; } } }
```

| probe | clang 19 before / after | clang 22 | g++ | kiln | keys before only | of them marked today |
|---|---|---|---|---|---|---|
| `h2a` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 2 | 0 |
| `h2ad` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 2 | 2 |
| `h2b` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 2 | 0 |
| `h2bd` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 2 | 2 |

`h2ad`: the marks on the two keys that differ:

```
< keys  key=alias:llvm::enable_if_t@9:41<false, void> discarded-only=candidate:llvm::json::operator<<(...)@16:21 for=written:operator@23:6@23:6
< keys  key=DEDUCE-VALUE-CTOR#default2/e0 discarded-only=candidate:llvm::json::operator<<(...)@16:21 for=written:operator@23:6@23:6
```

`h2bd`: besides the marked keys, one row of a specialization that both sides have differs in its target:

```
< 12:50-12:55  expr  'pickf' -> llvm::pickf@11:5 spec=llvm::Pk<llvm::Fwd>@12:27 how=both adl-ns=llvm@1:11 adl-cls=llvm::Fwd@10:8 adl-bring=llvm@1:11<-llvm::Fwd@10:8 routes=ord(llvm@1:11->llvm::pickf@11:5),adl-ns(llvm@1:11->llvm::p
> 12:50-12:55  expr  'pickf' -> llvm::pickf@28:30 spec=llvm::Pk<llvm::Fwd>@12:27 how=adl adl-ns=llvm@1:11 adl-cls=llvm::Fwd@10:8 adl-bring=llvm@1:11<-llvm::Fwd@10:8 routes=adl-ns(llvm@1:11->llvm::pickf@28:30)
```

## A second set of sources for the same cases

A second set of programs with the same edit, each as a header and a source file. The base program:

`dep/dep.h`:

```cpp
#pragma once
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> inline constexpr bool is_small = sizeof(T) < 8;
namespace json {
struct Value {
  template <class T, class = enable_if_t<is_small<T>>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
```

`a.cpp`:

```cpp
#include "dep/dep.h"
namespace llvm {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} // namespace json
} // namespace llvm
int main() { ::llvm::raw_ostream OS; return llvm::json::quote(OS, (char)120); }
```

After the edit the function `quote` and the qualified call in `main` are in another namespace. The ten shapes of `m2` replace the constructor of `Value` and add a function `later` that reads the result after `Fwd` is complete:

```cpp
// vconcept
template <class T> concept Complete = requires { sizeof(T); };
  template <class T, class U = Fwd, bool B = Complete<U>> Value(T) {}
int later() { return ::llvm::Complete<::llvm::Fwd>; }
// vclass
template <class T> struct Probe { enum { v = requires { sizeof(T); } }; };
  template <class T, class U = Fwd, int B = Probe<U>::v> Value(T) {}
int later() { return ::llvm::Probe<::llvm::Fwd>::v; }
// vsmem
template <class T> struct SM { static constexpr bool v = requires { sizeof(T); }; };
  template <class T, class U = Fwd, bool B = SM<U>::v> Value(T) {}
int later() { return ::llvm::SM<::llvm::Fwd>::v; }
// vfn
template <class T> constexpr bool probe() { return requires { sizeof(T); }; }
  template <class T, class U = Fwd, bool B = probe<U>()> Value(T) {}
int later() { return ::llvm::probe<::llvm::Fwd>(); }
// vnoex
template <class T> void g() noexcept(requires { sizeof(T); });
  template <class T, class U = Fwd, bool B = noexcept(g<U>())> Value(T) {}
int later() { return noexcept(::llvm::g<::llvm::Fwd>()); }
// vdefarg
template <class T> constexpr int h(int x = requires { sizeof(T); }) { return x; }
  template <class T, class U = Fwd, int B = sizeof(h<U>())> Value(T) {}
int later() { return ::llvm::h<::llvm::Fwd>(); }
// vdmi
template <class T> struct D { int x = requires { sizeof(T); }; };
  template <class T, class U = Fwd, int B = sizeof(D<U>{})> Value(T) {}
int later() { return ::llvm::D<::llvm::Fwd>{}.x; }
// vauto
template <bool> struct Sz { char c[1]; }; template <> struct Sz<true> { char c[2]; };
template <class T> auto pick() { return Sz<requires { sizeof(T); }>{}; }
  template <class T, class U = Fwd, int B = sizeof(pick<U>())> Value(T) {}
int later() { return sizeof(::llvm::pick<::llvm::Fwd>()) - 1; }
// vlambda
template <class T> struct L { static constexpr auto f = [] { return requires { sizeof(T); }; }; };
  template <class T, class U = Fwd, bool B = L<U>::f()> Value(T) {}
int later() { return ::llvm::L<::llvm::Fwd>::f(); }
// vadl
struct Fwd {};
int pickf(...);
template <class T> struct Pk { enum { v = sizeof(pickf(T())) == 1 }; };
  template <class T, class U = Fwd, int B = Pk<U>::v> Value(T) {}
namespace llvm { static char pickf(Fwd); }
int later() { return ::llvm::Pk<::llvm::Fwd>::v; }
```

| case | clang 19 before / after | clang 22 | g++ | kiln | keys before only | of them marked today | record lines that differ |
|---|---|---|---|---|---|---|---|
| `base` | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | 2 | 0 | 10 |
| `base2` | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | 0 | 0 | 2 |
| `base3` | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | 0 | 0 | 1 |
| `f1` | exit 12 / exit 2 | exit 12 / exit 2 | exit 12 / exit 2 | exit 12 / exit 2 | 4 | 4 | 36 |
| `f1amb` | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | 2 | 0 | 12 |
| `f1inl` | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | exit 2 / exit 2 | 2 | 0 | 12 |
| `m1e` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 2 | 2 | 11 |
| `m1eh` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 2 | 2 | 11 |
| `m2` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 0 |
| `m2h` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 0 |
| `m3` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 2 | 0 | 11 |
| `vconcept` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 0 |
| `vclass` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 2 |
| `vsmem` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 1 |
| `vfn` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 1 |
| `vnoex` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 1 |
| `vdefarg` | exit 0 / exit 1 | exit 0 / exit 1 | exit 1 / exit 1 | exit 0 / exit 1 | 0 | 0 | 2 |
| `vdmi` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 1 |
| `vauto` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 2 |
| `vlambda` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 1 |
| `vadl` | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | exit 0 / exit 1 | 0 | 0 | 4 |

The last column counts differing record lines after the rows that only restate the moved function are left out. `f1inl` is `h1`; its symbols are those of `h1` with every compiler. g++ gives 1 on both sides for `vdefarg`; the other compilers give 0 and 1.

For `vconcept` the two records have no `keys` line at all:

```
keys lines before: 0, after: 0
```

## The same units with and without the losing trial

The losing trial skipped by a hand-written skip list (commands above); objects compared byte for byte; diagnostics counted.

| unit | objects | symbols that differ | diagnostics with / without |
|---|---|---|---|
| `real` | equal | none | 0 / 0 |
| `base` | equal | none | 0 / 0 |
| `h1` | differ | without: T llvm::g(llvm::X) | 0 / 0 |
| `h1d` | differ | with: W llvm::g(llvm::X);without: T llvm::g(llvm::X) | 0 / 0 |
| `h2a` | differ | none | 0 / 0 |
| `h2b` | differ | none | 0 / 0 |
| `vconcept` | differ | none | 0 / 0 |
| `vclass` | differ | none | 0 / 0 |
| `vdmi` | differ | none | 0 / 0 |
| `m2` | differ | none | 0 / 0 |

Where the symbols are the same and the objects differ, the difference is in the code of `main` or `later` (the constant that the program returns).

## real, measured: what the losing trial forms, and when

The unit of the first part (`real`), C++17, with the include directories of LLVM 19. Three more runs: the lost trial skipped; the unit cut by a fatal error (an `#include` of a file that does not exist) immediately before the call statement (`CUT1`) and immediately after it (`CUT2`); the cut after the statement with the trial skipped; and the two cuts again with `-fclang-compat=19`. A fatal error stops the parse, runs no end-of-unit instantiation, and the record is still dumped (checked on a small program: a key formed in a function template body that is instantiated at the end of the unit is absent at the cut, a key formed by a deduction before the cut is present).

```
keys: whole unit 3488, whole unit without the trial 3472, unit after the edit 3472
keys only with the trial: 16; only without: 0; without the trial vs after the edit: 0 differ
record lines only with the trial: 118 (keys lines 85, row lines 33); only without: 0
keys at CUT1: 2656; at CUT2: 2672; at CUT2 without the trial: 2656
keys formed by the call statement: 16; without the trial: 0
keys formed by the call statement with -fclang-compat=19: 17; the one that the default level does not form: deduce:llvm::operator<<(type-parameter-0-0 &&, const type-parameter-0-1 &) -> typename std::enab…
specializations with rows first seen in the call statement: 13; without the trial: 0; of them present anywhere in the unit without the trial: 0
```

Places of the seven keys that both sides have and that the losing candidate also uses:

| key | at CUT1 | at CUT2 without the trial | at CUT2 | whole unit without the trial | whole unit |
|---|---|---|---|---|---|
| `alias:std::__bool_constant<false>` | 206 | 206 | 207 | 279 | 280 |
| `alias:std::__bool_constant<true>` | 276 | 276 | 277 | 369 | 370 |
| `alias:std::__enable_if_t<false, void>` | 121 | 121 | 122 | 182 | 183 |
| `alias:std::__enable_if_t<true, void>` | 279 | 279 | 280 | 377 | 378 |
| `alias:std::enable_if_t<false, void>` | 44 | 44 | 47 | 49 | 52 |
| `alias:std::enable_if_t<true, void>` | 52 | 52 | 53 | 52 | 53 |
| `var-init:std::is_integral_v<unsigned char>` | 1 | 1 | 3 | 1 | 3 |

The specializations with rows that the call statement forms:

```
llvm::json::Value::Value<unsigned char, void, void, void>@JSON.h:355:3
llvm::json::is_uint_64_bit_v<unsigned char>@JSON.h:79:16
std::__and_<std::is_arithmetic<unsigned char>, std::__not_<std::is_signed<unsigned char>>>@type_traits:198:12
std::__detail::__and_fn<std::is_arithmetic<unsigned char>, std::__not_<std::is_signed<unsigned char>>>@type_traits:182:12
std::__is_signed_helper<unsigned char>@type_traits:945:12
std::__not_<std::is_signed<unsigned char>>@type_traits:203:12
std::__or_<std::is_integral<unsigned char>, std::is_floating_point<unsigned char>>@type_traits:193:12
std::is_arithmetic<unsigned char>@type_traits:716:12
std::is_floating_point<unsigned char>@type_traits:521:12
std::is_floating_point_v<unsigned char>@type_traits:3258:25
std::is_signed<unsigned char>@type_traits:952:12
std::is_unsigned<unsigned char>@type_traits:958:12
std::is_unsigned_v<unsigned char>@type_traits:3395:25
```

## sc1 to sc4, rev, rw: exits of resolution

`sc1`:

```cpp
void f(int);
void f(const int &);
template <class T> void f(T *);
void g() { f(1); }
```

`sc2`:

```cpp
struct A {};
int f(A);            // perfect for an lvalue A? (by value: identity)
int f(const A &);    // reference binding to a differently qualified type
template <class T> int f(T *);
int g(A a) { return f(a); }
```

`sc4`:

```cpp
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct V { template <class T, class = enable_if_t<sizeof(T) == 4>> V(T) {} };
int f(V) { return 1; }                 // viable through V(T), not a perfect match
int f(int) { return 2; }               // perfect match
template <class T> int f(T, T) { return 3; }   // a template: deferred where resolution has two phases
int main() { return f(1); }
```

| program | clang 19 | clang 22 | g++ | kiln, default | kiln `-fclang-compat=19` | kiln `-fclang-compat=22` |
|---|---|---|---|---|---|---|
| `sc1` | rejects | rejects | rejects | accepts | rejects | accepts |
| `sc2` | rejects | rejects | rejects | accepts | rejects | accepts |
| `sc3` | accepts | accepts | accepts | accepts | accepts | accepts |
| `sc4` | accepts | accepts | accepts | accepts | accepts | accepts |

The rejections of `sc1` and `sc2` are "call to `f` is ambiguous". `sc3` is `sc2` with `f(A &&)` for `f(A)` and an rvalue argument. `sc4`: the program returns 2 with every compiler and at both levels, and the record is byte-identical at both levels.

`rev`:

```cpp
struct S { bool operator==(const S &) { return true; } };   // not const: its reversed form is as good for one operand, worse for the other
int main() { S a, b; return a == b ? 2 : 3; }
```

```
clang++-19: exit 2 ; warning: ISO C++20 considers use of overloaded operator '==' (with operand types 'S' and 'S') to be ambiguous despite there being a unique b
clang++-22: exit 2 ; warning: ISO C++20 considers use of overloaded operator '==' (with operand types 'S' and 'S') to be ambiguous despite there being a unique b
g++: exit 2 ; warning: C++20 says that these are ambiguous, even though the second is reversed:
kiln++: exit 2 ; warning: ISO C++20 considers use of overloaded operator '==' (with operand types 'S' and 'S') to be ambiguous despite there being a unique b
trial identities logged for S::operator== : 1
```

`rw`: what an operator row says about the chosen candidate today.

```cpp
struct A {};
struct B { bool operator==(const A &) const { return true; } };
int main() { A a; B b; bool p = b == a; bool q = a == b; bool r = b != a; bool s = a != b; int i = 1; bool t = i == i; return p + q + r + s + t; }
```

```
3:35-3:37  operator  '==' -> B::operator==@2:17 in=p@3:29 how=member
3:52-3:54  operator  '==' -> B::operator==@2:17 in=q@3:46 rewritten reversed how=member
3:69-3:71  operator  '!=' -> B::operator==@2:17 in=r@3:63 rewritten how=member
3:86-3:88  operator  '!=' -> B::operator==@2:17 in=s@3:80 rewritten reversed how=member
```

A built-in winner with a class operand, from `match` below: `3:61-3:62  operator  '&' -> (builtin) in=main@3:5 how=builtin …`.

## lz, dg: a special member declared late, deduction guides formed early

`lz`: the implicit copy constructor of `Value` is deleted or not depending on whether `Fwd` is complete when it is declared.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct Fwd; template <class T> struct Holder { Holder() = default; Holder(const Holder &) requires (requires { sizeof(T); }) {} };
namespace json {
struct Value {
  Holder<Fwd> h; template <class T, class = enable_if_t<sizeof(T) == 1>> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { struct Fwd {}; } template <class V> constexpr bool copyable = requires (const V &v) { V(v); };
int main() { ::llvm::raw_ostream OS; int q = NS::json::quote(OS, (char)120); return copyable<llvm::json::Value> ? 0 : 1; }
```

`dg`: the losing candidate performs class template argument deduction on `Box` before `Box` is defined.

```cpp
namespace llvm {
struct raw_ostream {
  int last = 0;
  raw_ostream &operator<<(char C) { last = 1; return *this; }
  raw_ostream &operator<<(unsigned char C) { last = 2; return *this; }
};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> struct Box;
namespace json {
struct Value {
  template <class T, class = decltype(Box(T()))> Value(T) {}
};
inline raw_ostream &operator<<(raw_ostream &OS, const Value &) { OS.last = 3; return OS; }
} // namespace json
} // namespace llvm
namespace NS {
namespace json {
int quote(::llvm::raw_ostream &OS, char S) {
  unsigned char C = S;
  OS << C;
  return OS.last;
}
} }
namespace llvm { template <class T> struct Box { Box(T) {} int v = 3; }; } int later() { llvm::Box b(1); return b.v; }
int main() { ::llvm::raw_ostream OS; int q = NS::json::quote(OS, (char)120); return later(); }
```

| probe | clang 19 before / after | clang 22 | g++ | kiln |
|---|---|---|---|---|
| `lz` | exit 1 / exit 1 | exit 1 / exit 1 | exit 1 / exit 1 | exit 1 / exit 1 |
| `dg` | error / exit 3 | error / exit 3 | error / exit 3 | exit 3 / exit 3 |

The error of `dg` before the edit, with clang and g++, is at the later `llvm::Box b(1)`: no viable constructor or deduction guide.

## match: a candidate that is never viable, inside a partial specialization match

Reduced from real code. `dep/dep.h`:

```cpp
template <bool B, class T> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
namespace llvm {
struct raw_ostream { int n = 0; };
template <class S, class T>
typename enable_if<__is_base_of(raw_ostream, S), S &>::type operator<<(S &&os, const T &v) { return os; }
}
namespace testing {
template <class T> T decl();
struct Os { int n = 0; };
struct Blocker {};
void operator<<(Blocker, Blocker);
template <class T> struct Proxy { const T &v; friend Os &operator<<(Os &s, const Proxy &p) { s.n = 7; return s; } };
template <class T> struct Switch { static const Proxy<T> printable(const T &v) { return {v}; } };
template <class T> decltype(auto) printable(const T &v) { return Switch<T>::printable(v); }
struct ByStream {
  template <class T> static auto print(const T &v, Os *os) -> decltype((void)(*os << testing::printable(v))) { *os << testing::printable(v); }
};
struct ByBytes { template <class T> static void print(const T &, Os *os) { os->n = 1; } };
template <class T, class E, class P, class... Q> struct Find : Find<T, E, Q...> {};
template <class T, class P, class... Q>
struct Find<T, decltype(P::print(decl<const T &>(), nullptr)), P, Q...> { using type = P; };
template <class T> void show(const T &v, Os *os) { Find<T, void, ByStream, ByBytes>::type::print(v, os); }
}
```

`a.cpp` before the edit (after it, `Cost` is in a namespace `moved`):

```cpp
#include "dep/dep.h"
namespace llvm { struct Cost { int v = 0; }; }
int main() { testing::Os os; llvm::Cost c; testing::show(c, &os); return os.n; }
```

```
clang++-19: before exit 7, after exit 7
clang++-22: before exit 7, after exit 7
g++: before exit 7, after exit 7
kiln++: before exit 7, after exit 7
keys lines before: 15, after: 8
```

Key lines before the edit (`DEDUCE-OP` is the key `deduce:llvm::operator<<(…)<testing::Os &, testing::Proxy<llvm::Cost>>`, `OP` the candidate):

```
keys  key=DEDUCE-OP#signature/e0 rows=1 unaccounted=0 failed cert=1
keys  key=DEDUCE-OP#signature/e0 fail=sema_typename_nested_not_found_requirement at=dep.h:6:56
keys  key=DEDUCE-OP#signature/e0 place=spec:operator@dep.h:17:116 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34
keys  key=DEDUCE-OP#signature/e0 place=spec:operator@dep.h:17:83 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34
keys  key=DEDUCE-OP#signature/e0 discarded-only=candidate:OP@dep.h:6:61 for=spec:operator@dep.h:17:116 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34@dep.h:17:116
keys  key=DEDUCE-OP#signature/e0 discarded-only=candidate:OP@dep.h:6:61 for=spec:operator@dep.h:17:83 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34@dep.h:17:83
keys  key=PARTIAL-FIND rows=2 unaccounted=1 cert=0
keys  key=PARTIAL-FIND delegation=DEDUCE-OP#signature/e0
keys  key=PARTIAL-FIND place=spec-entry:nns@dep.h:23:52 in=testing::show<llvm::Cost>@dep.h:23:25
keys  key=PARTIAL-FIND place=unplaced reason=unrecorded-selection
keys  key=PARTIAL-FIND unaccounted-misses=1
```

Key lines after the edit:

```
keys  key=PARTIAL-FIND rows=2 unaccounted=1 cert=0
keys  key=PARTIAL-FIND place=spec-entry:nns@dep.h:23:52 in=testing::show<moved::Cost>@dep.h:23:25
keys  key=PARTIAL-FIND place=unplaced reason=unrecorded-selection
keys  key=PARTIAL-FIND unaccounted-misses=1
```

The rows of the two selections, on both sides (before the edit shown):

```
dep.h:17:83-17:85  operator  '<<' -> testing::operator<<@dep.h:13:58 spec=testing::ByStream::print<llvm::Cost>@dep.h:17:34 how=adl adl-ns=testing@dep.h:8:11,llvm@dep.h:3:11
dep.h:17:116-17:118  operator  '<<' -> testing::operator<<@dep.h:13:58 spec=testing::ByStream::print<llvm::Cost>@dep.h:17:34 how=adl adl-ns=testing@dep.h:8:11,llvm@dep.h:3:11
dep.h:22:28-22:33  expr  'print' -> testing::ByStream::print<llvm::Cost>@dep.h:17:34 found=testing::ByStream::print@dep.h:17:34 key=PARTIAL-FIND
```

The existing two-pass check on the unit before the edit (log, then skip every discarded trial): lines that the skipped run does not have,

```
< dep.h:6:56-6:60  type  'type' -> (unresolved) key=DEDUCE-OP#signature/e0 naming=enable_if<false, testing::Os &>@dep.h:1:35 failed
< keys  key=DEDUCE-OP#signature/e0 rows=1 unaccounted=0 failed cert=1
< keys  key=DEDUCE-OP#signature/e0 fail=sema_typename_nested_not_found_requirement at=dep.h:6:56
< keys  key=DEDUCE-OP#signature/e0 place=spec:operator@dep.h:17:116 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34
< keys  key=DEDUCE-OP#signature/e0 place=spec:operator@dep.h:17:83 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34
< keys  key=DEDUCE-OP#signature/e0 discarded-only=candidate:OP@dep.h:6:61 for=spec:operator@dep.h:17:116 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34@dep.h:17:116
< keys  key=DEDUCE-OP#signature/e0 discarded-only=candidate:OP@dep.h:6:61 for=spec:operator@dep.h:17:83 in=testing::ByStream::print<llvm::Cost>@dep.h:17:34@dep.h:17:83
< keys  key=PARTIAL-FIND delegation=DEDUCE-OP#signature/e0
keys of the skipped run compared with the keys after the edit (names aside): identical
```

Two controls. `ctl`: `Cost` in a namespace `other`, where no such candidate is found. `ctl2`: the return type of `print` is `decltype(void())`, so the match makes no operator selection.

```
ctl:  rows=2 unaccounted=1 cert=0; 1 unrecorded-selection line, 0 delegation lines
ctl2: rows=2 unaccounted=0 cert=1; 1 unrecorded-selection line, 0 delegation lines on the match key
```

## fr_inline: an observation outside the design

```cpp
struct X {};
int g(X);
template <int M> struct W { friend inline int g(X); };   // W is never instantiated
int g(X) { return 5; }
```

```
clang++-19: T g(X);
clang++-22: T g(X);
g++: T g(X);
kiln++: no symbol for g
```
