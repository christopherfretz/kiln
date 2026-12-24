# Programs whose form the tests of WP-5906 lack

Compared: the test files that WP-5906 adds or changes at `dcf5571aa3` (conformance, stress, the PCH and module tests of the driver)
with the grid of WP-6184 (an array type over a class, named while the class is incomplete: 23 forms of the type, 24 places, 16 kinds of class).
One program for each form that no test has. The defect is always the same: on main the array keeps size 0 and alignment 1.

Command: `<compiler> -std=c++20 t.cpp -o t && ./t`; kiln at both levels with `-fclang-compat=22` / `-fclang-compat=19`.
Main is `a48f1b596`; WP-5906 is an optimized build of `dcf5571aa3` with debug assertions and overflow checks.
Output, where not said otherwise: constant `sizeof(S[3])` and `alignof(S[3])` | the emitted `sizeof(S[2][3])` | steps through the array in a constant expression.

## A. Forms

### 1. Enumerator in the class's own list

```cpp
extern "C" int printf(const char *, ...);
struct S {
  enum { Y = sizeof(S (*)[3]) };
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 2. Enumerator of a nested class, over the enclosing class

```cpp
extern "C" int printf(const char *, ...);
struct S {
  struct N { enum { Y = sizeof(S (*)[3]) }; };
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 3. Bit-field width

```cpp
extern "C" int printf(const char *, ...);
struct S {
  int b : sizeof(S (*)[3]);
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `24 4 | 48 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `24 4 | 48`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `24 4 | 48`; WP-5906 19 `24 4 | 48`

### 4. Bound of a member array

```cpp
extern "C" int printf(const char *, ...);
struct S {
  char c[sizeof(S (*)[3])];
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `36 4 | 72 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `36 4 | 72`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `36 4 | 72`; WP-5906 19 `36 4 | 72`

### 5. `alignas` of a member

```cpp
extern "C" int printf(const char *, ...);
struct S {
  alignas(sizeof(S (*)[3])) char c;
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `24 8 | 48 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `24 8 | 48`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `24 8 | 48`; WP-5906 19 `24 8 | 48`

### 6. Template argument and `decltype` in a member function's declaration

```cpp
extern "C" int printf(const char *, ...);
template <unsigned long> struct I {};
struct S {
  static I<sizeof(S (*)[3])> f();
  static decltype(sizeof(S (*)[3])) g();
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 7. Friend declaration

```cpp
extern "C" int printf(const char *, ...);
template <unsigned long> struct I {};
struct S {
  friend I<sizeof(S (*)[3])> f(S *);
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 8. After `struct S;`: the bound of another array

```cpp
extern "C" int printf(const char *, ...);
struct S;
extern char early[sizeof(S (*)[3])];
struct S { int a; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 9. After `struct S;`: a template argument that is not a pointer

```cpp
extern "C" int printf(const char *, ...);
template <unsigned long> struct I {};
struct S;
I<sizeof(S (*)[3])> early;
struct S { int a; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 10. Pointer to a pointer to the array

```cpp
extern "C" int printf(const char *, ...);
struct S { enum { Y = sizeof(S (**)[3]) }; int a; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 11. `_Atomic` pointer to the array

```cpp
extern "C" int printf(const char *, ...);
struct S { enum { Y = sizeof(_Atomic(S (*)[3])) }; int a; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- g++ 14: error: no `_Atomic` in C++
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 12. Array pointer as a member of a class template instantiated in the class

```cpp
extern "C" int printf(const char *, ...);
template <class T> struct P { T (*p)[3]; };
struct S { enum { Y = sizeof(P<S>) }; int a; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 13. Parameter of a lambda called in the class

```cpp
extern "C" int printf(const char *, ...);
struct S {
  enum { Y = [](S (*p)[3]) { return p == nullptr ? 8 : 9; }(nullptr) };
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 14. Local variables of a lambda called in the class

```cpp
extern "C" int printf(const char *, ...);
struct S {
  enum { Y = [] { S (*p)[3] = nullptr; S (*q)[3] = p; return q == p ? 8 : 9; }() };
  int a;
};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 15. `_Atomic(S)` of a class completed later, in C++ (the tests have it in C only)

Output: `sizeof(_Atomic(S)[3])`, `alignof(_Atomic(S))` | emitted `sizeof(_Atomic(S))`. Clang refuses the program; whether kiln should is WP-6192.

```cpp
extern "C" int printf(const char *, ...);
struct S;
enum { Y = sizeof(_Atomic(S) *) };
struct S { int a, b; };
constexpr unsigned long size = sizeof(_Atomic(S)[3]), al = alignof(_Atomic(S));
__attribute__((noinline)) unsigned long emitted() { return sizeof(_Atomic(S)); }
int main() { printf("%lu %lu | %lu\n", size, al, emitted()); }
```

- clang 22, clang 19: error: _Atomic cannot be applied to incomplete type 'S' 
- g++ 14: error: no `_Atomic` in C++
- main 22, main 19: `3 1 | 1`
- WP-5906 22, WP-5906 19: `24 8 | 8`

### 16. Class with a virtual base

No steps, since such a class is not literal. Emitted: `sizeof(S[2][3]) + sizeof(H)` (144 + 80); on main the first is 0.

```cpp
extern "C" int printf(const char *, ...);
struct B { long x; };
struct S;
constexpr S (*early)[3] = nullptr;
struct S : virtual B { int a = 1; };
struct H { char c; S a[3]; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]) + sizeof(H); }
int main() { printf("%lu %lu | %lu\n", size, al, emitted()); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `72 8 | 224`
- main 22, main 19: `0 1 | 80`

### 17. Class with a base that has data

```cpp
extern "C" int printf(const char *, ...);
struct B { long x = 7; };
struct S;
constexpr S (*early)[3] = nullptr;
struct S : B { int a = 1; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `48 8 | 96 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `48 8 | 96`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `48 8 | 96`; WP-5906 19 `48 8 | 96`

### 18. Empty class

```cpp
extern "C" int printf(const char *, ...);
struct S;
constexpr S (*early)[3] = nullptr;
struct S {};
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `3 1 | 6 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (cannot refer to element 1 of non-array object in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `3 1 | 6`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `3 1 | 6`; WP-5906 19 `3 1 | 6`

### 19. `[[no_unique_address]]` member

```cpp
extern "C" int printf(const char *, ...);
struct E {};
struct S;
constexpr S (*early)[3] = nullptr;
struct S { [[no_unique_address]] E e; int a; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 20. Packed class

```cpp
extern "C" int printf(const char *, ...);
struct S;
constexpr S (*early)[3] = nullptr;
struct __attribute__((packed)) S { int a; char c; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `15 1 | 30 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `15 1 | 30`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `15 1 | 30`; WP-5906 19 `15 1 | 30`

### 21. Trailing zero-length array

Sizes only: the steps meet the crash of part C.

```cpp
extern "C" int printf(const char *, ...);
struct S;
constexpr S (*early)[3] = nullptr;
struct S { int a; int z[0]; };
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
int main() { printf("%lu %lu | %lu\n", size, al, emitted()); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24`
- main 22, main 19: `0 1 | 0`

### 22. Local class of a function

```cpp
extern "C" int printf(const char *, ...);
inline auto make() {
  struct S { enum { Y = sizeof(S (*)[3]) }; int a; };
  return S();
}
typedef decltype(make()) S;
constexpr unsigned long size = sizeof(S[3]), al = alignof(S[3]);
__attribute__((noinline)) unsigned long emitted() { return sizeof(S[2][3]); }
constexpr long step() { S a[2][3]{}; S(*p)[3] = a; ++p; S *q = *p + 2; return (p - a) * 10 + (q - *p); }
constexpr long stepped = step();
int main() { printf("%lu %lu | %lu | %ld\n", size, al, emitted(), stepped); }
```

- clang 22, clang 19, g++ 14, WP-5906 22, WP-5906 19: `12 4 | 24 | 12`
- main 22, main 19: error: constexpr variable 'stepped' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- without `step` and `stepped` (constant size, alignment, emitted size): clang 22 `12 4 | 24`; main 22 `0 1 | 0`; main 19 `0 1 | 0`; WP-5906 22 `12 4 | 24`; WP-5906 19 `12 4 | 24`

### 23. Const member of a class whose array was named early (must be refused)

Main refuses it too, but for another reason: it takes the array to have no elements.

```cpp
extern "C" int printf(const char *, ...);
struct S;
constexpr S (*early)[2] = nullptr;
struct S { const int c = 3; };
constexpr int change() {
  S a[2];
  const_cast<int &>(a[1].c) = 7;
  return a[1].c;
}
constexpr int changed = change();
int main() { printf("%d\n", changed); }
```

- clang 22, clang 19, WP-5906 22, WP-5906 19: error: constexpr variable 'changed' must be initialized by a constant expression (modification of object of const-qualified type 'const int' is not allowed in a constant expression)
- g++ 14: error: modifying a const object ‘(int&)(& a[1].S::c)’ is not allowed in a constant expression
- main 22, main 19: error: constexpr variable 'changed' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)

## B. Stored files

### 24. A constexpr function and a variable template read from a stored file

The tests store constants and constexpr objects, not these two; the class names its array in its own list. Output: the constant, the function, the variable template, a new `sizeof(S[3])`.

`h.h`:

```cpp
struct S { enum { Y = sizeof(S (*)[3]) }; int a; };
inline constexpr unsigned long z = sizeof(S[3]);
constexpr unsigned long f() { return sizeof(S[3]); }
template <class T> inline constexpr unsigned long v = sizeof(T[3]);
```

`m.cppm`:

```cpp
export module m;
export struct S { enum { Y = sizeof(S (*)[3]) }; int a; };
export inline constexpr unsigned long z = sizeof(S[3]);
export constexpr unsigned long f() { return sizeof(S[3]); }
export template <class T> inline constexpr unsigned long v = sizeof(T[3]);
```

`t.cpp` (with `import m;` as its first line for the module):

```cpp
extern "C" int printf(const char *, ...);
int main() { printf("%lu %lu %lu %lu\n", z, f(), v<S>, sizeof(S[3])); }
```

```
<compiler> -std=c++20 -x c++-header h.h -o h.pch && <compiler> -std=c++20 -include-pch h.pch t.cpp -o t && ./t
<kiln> -std=c++20 KIND --precompile m.cppm -o m.pcm && <kiln> -std=c++20 KIND -fmodule-file=m=m.pcm t.cpp -o t && ./t
```

KIND is `-fkiln-bmi-kind=1`, `-fkiln-bmi-kind=2` or `-fkiln-bmi-image`; clang takes none, and `m.pcm` as an input too. g++ 14 was not run here.

- clang 22, clang 19, PCH and module: `12 12 12 12`
- main 22, main 19, PCH and kind 1: `0 0 0 0`
- main 22, main 19, kind 2 and image: `0 12 12 12`
- WP-5906 22, WP-5906 19, PCH and all three kinds: `12 12 12 12`

## C. A crash that WP-5906 does not cure

### 25. An array of a class with a trailing `char z[0]` in a constant expression: CRASHES MAIN AND WP-5906

A separate defect: the class is complete before the array is named, and no form of part A is needed.

```cpp
extern "C" int printf(const char *, ...);
struct S { int a; char z[0]; };
constexpr int f() { S l[2]{}; return l[1].a; }
constexpr int value = f();
int main() { printf("%d\n", value); }
```

- clang 22, clang 19, g++ 14: `0`
- main 22, main 19, WP-5906 22, WP-5906 19: CRASH: internal compiler error: index out of bounds: the len is 1 but the index is 1

With the array named early, main refuses the program instead, and WP-5906 reaches the crash:

```cpp
extern "C" int printf(const char *, ...);
struct S;
constexpr S (*early)[2] = nullptr;
struct S { int a; char z[0]; };
constexpr int f() { S l[2]{}; return l[1].a; }
constexpr int value = f();
int main() { printf("%d\n", value); }
```

- clang 22, clang 19, g++ 14: `0`
- main 22, main 19: error: constexpr variable 'value' must be initialized by a constant expression (construction of dereferenced one-past-the-end pointer is not allowed in a constant expression)
- WP-5906 22, WP-5906 19: CRASH: internal compiler error: index out of bounds: the len is 1 but the index is 1

## D. Cost

### 26. A pointer to a very large array of a class with a union member

```cpp
struct S { S (*n)[1ul << 26]; union { int u; float f; }; };
constexpr S *p = nullptr;
static_assert(sizeof(S) >= 4);
```

`<compiler> -std=gnu++20 -fsyntax-only t.cpp`, peak memory and time (time measured under load); accepted by all.

- clang 22: 89 MB, 0.03 s; clang 19: 87 MB, 0.05 s; g++ 14: 14 MB, 0.01 s
- main 22, main 19: 22 MB, 0.01 s
- WP-5906 22: 1,073 MB, 0.75 s; WP-5906 19: 1,073 MB, 0.87 s (and with `1ul << 28`: 4,218 MB, 3.0 s)

The same with `enum { Y = sizeof(S (*)[1ul << 26]) };` in the class. Main needs this memory too when the class is complete before the array is named (level 22: 1,070 MB, 1.4 s).
