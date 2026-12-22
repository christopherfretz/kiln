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
