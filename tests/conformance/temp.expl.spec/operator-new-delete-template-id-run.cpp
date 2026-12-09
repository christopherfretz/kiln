// [temp.expl.spec], [temp.explicit], [over.oper], [basic.stc.dynamic],
// [class.free], [expr.new], [expr.delete]: explicit instantiations and
// explicit specializations of `operator new`, `operator new[]`,
// `operator delete`, and `operator delete[]` function templates named with a
// template-id (`operator new<T>`, etc.), at global scope, non-template class
// scope, and class-template scope (including `Q::template operator ...<...>`
// and implicit `noexcept` on deallocation specializations), while preserving
// usual deallocation function selection for `delete` and `delete[]` (WP-4876).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: global_inst 1 1 1 1
//@ stdout: global_spec 10 10 10 10
//@ stdout: global_qual 2 2 2 2
//@ stdout: class_inst 1 1 1 1
//@ stdout: class_spec 10 10 10 10
//@ stdout: class_inclass 100 100 100 100
//@ stdout: tmpl_inst 1 1 1 1
//@ stdout: tmpl_spec 10 10 10 10
//@ stdout: tmpl_inclass 100 100 100 100
//@ stdout: usual_del 1 1 1 1
#include <cstddef>
#include <cstdio>
#include <cstdlib>

struct Counter {
  int n = 0;
  int d = 0;
  int an = 0;
  int ad = 0;
};

struct InstTag : Counter {};
struct SpecTag : Counter {};
struct QualTag : Counter {};
struct InClassTag : Counter {};

// ---- Global scope: all four allocation/deallocation operator templates ----

template <class T>
void* operator new(std::size_t sz, T* t) {
  ++t->n;
  return std::malloc(sz ? sz : 1);
}
template <class T>
void* operator new[](std::size_t sz, T* t) {
  ++t->an;
  return std::malloc(sz ? sz : 1);
}
template <class T>
void operator delete(void* p, T* t) noexcept {
  ++t->d;
  std::free(p);
}
template <class T>
void operator delete[](void* p, T* t) {  // implicitly noexcept ([except.spec]/9)
  ++t->ad;
  std::free(p);
}

// Explicit instantiation declarations and definitions (unqualified).
extern template void* operator new<InstTag>(std::size_t, InstTag*);
extern template void* operator new[]<InstTag>(std::size_t, InstTag*);
extern template void operator delete<InstTag>(void*, InstTag*) noexcept;
extern template void operator delete[]<InstTag>(void*, InstTag*);

template void* operator new<InstTag>(std::size_t, InstTag*);
template void* operator new[]<InstTag>(std::size_t, InstTag*);
template void operator delete<InstTag>(void*, InstTag*) noexcept;
template void operator delete[]<InstTag>(void*, InstTag*);

// Explicit instantiation definitions (qualified `::operator ...<...>`).
template void* ::operator new<QualTag>(std::size_t, QualTag*);
template void* ::operator new[]<QualTag>(std::size_t, QualTag*);
template void ::operator delete<QualTag>(void*, QualTag*) noexcept;
template void ::operator delete[]<QualTag>(void*, QualTag*);

// Explicit specializations: forward declarations then definitions (including
// omitted `noexcept` on `operator delete[]<SpecTag>`).
template <>
void* operator new<SpecTag>(std::size_t, SpecTag*);
template <>
void* operator new[]<SpecTag>(std::size_t, SpecTag*);
template <>
void operator delete<SpecTag>(void*, SpecTag*) noexcept;
template <>
void operator delete[]<SpecTag>(void*, SpecTag*);

template <>
void* operator new<SpecTag>(std::size_t sz, SpecTag* t) {
  t->n += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void* operator new[]<SpecTag>(std::size_t sz, SpecTag* t) {
  t->an += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void operator delete<SpecTag>(void* p, SpecTag* t) noexcept {
  t->d += 10;
  std::free(p);
}
template <>
void operator delete[]<SpecTag>(void* p, SpecTag* t) {
  t->ad += 10;
  std::free(p);
}

struct ThrowGlobal {
  int x;
  ThrowGlobal() : x(0) { throw 1; }
};

// ---- Class scope (non-template class) ----

static int g_class_usual_del = 0;
static int g_class_usual_adel = 0;

struct S {
  int v = 0;
  S() = default;
  explicit S(bool do_throw) {
    if (do_throw) throw 1;
  }

  // Mix of explicit `static` and implicit-static ([class.free]/1).
  template <class T>
  static void* operator new(std::size_t sz, T* t) {
    ++t->n;
    return std::malloc(sz ? sz : 1);
  }
  template <class T>
  void* operator new[](std::size_t sz, T* t) {
    ++t->an;
    return std::malloc(sz ? sz : 1);
  }
  template <class T>
  static void operator delete(void* p, T* t) noexcept {
    ++t->d;
    std::free(p);
  }
  template <class T>
  void operator delete[](void* p, T* t) {
    ++t->ad;
    std::free(p);
  }

  // In-class explicit specializations (without `static` storage class).
  template <>
  void* operator new<InClassTag>(std::size_t sz, InClassTag* t) {
    t->n += 100;
    return std::malloc(sz ? sz : 1);
  }
  template <>
  void* operator new[]<InClassTag>(std::size_t sz, InClassTag* t) {
    t->an += 100;
    return std::malloc(sz ? sz : 1);
  }
  template <>
  void operator delete<InClassTag>(void* p, InClassTag* t) noexcept {
    t->d += 100;
    std::free(p);
  }
  template <>
  void operator delete[]<InClassTag>(void* p, InClassTag* t) {
    t->ad += 100;
    std::free(p);
  }

  // Usual allocation/deallocation functions (must stay selected for `new`/`delete`).
  static void* operator new(std::size_t sz) { return std::malloc(sz ? sz : 1); }
  static void* operator new[](std::size_t sz) { return std::malloc(sz ? sz : 1); }
  static void operator delete(void* p) noexcept {
    ++g_class_usual_del;
    std::free(p);
  }
  static void operator delete[](void* p) noexcept {
    ++g_class_usual_adel;
    std::free(p);
  }
};

// Out-of-line explicit instantiations (both with and without `template` keyword).
extern template void* S::operator new<InstTag>(std::size_t, InstTag*);
extern template void* S::operator new[]<InstTag>(std::size_t, InstTag*);
extern template void S::operator delete<InstTag>(void*, InstTag*) noexcept;
extern template void S::operator delete[]<InstTag>(void*, InstTag*);

template void* S::template operator new<InstTag>(std::size_t, InstTag*);
template void* S::template operator new[]<InstTag>(std::size_t, InstTag*);
template void S::template operator delete<InstTag>(void*, InstTag*) noexcept;
template void S::template operator delete[]<InstTag>(void*, InstTag*);

// Out-of-line explicit specializations (forward decl + definition).
template <>
void* S::operator new<SpecTag>(std::size_t, SpecTag*);
template <>
void* S::operator new[]<SpecTag>(std::size_t, SpecTag*);
template <>
void S::operator delete<SpecTag>(void*, SpecTag*) noexcept;
template <>
void S::operator delete[]<SpecTag>(void*, SpecTag*);

template <>
void* S::operator new<SpecTag>(std::size_t sz, SpecTag* t) {
  t->n += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void* S::operator new[]<SpecTag>(std::size_t sz, SpecTag* t) {
  t->an += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void S::operator delete<SpecTag>(void* p, SpecTag* t) noexcept {
  t->d += 10;
  std::free(p);
}
template <>
void S::operator delete[]<SpecTag>(void* p, SpecTag* t) {
  t->ad += 10;
  std::free(p);
}

struct SThrow : S {
  SThrow() : S(true) {}
};

// ---- Class-template scope ----

template <class U>
struct C {
  U u{};

  template <class T>
  static void* operator new(std::size_t sz, T* t) {
    ++t->n;
    return std::malloc(sz ? sz : 1);
  }
  template <class T>
  static void* operator new[](std::size_t sz, T* t) {
    ++t->an;
    return std::malloc(sz ? sz : 1);
  }
  template <class T>
  static void operator delete(void* p, T* t) noexcept {
    ++t->d;
    std::free(p);
  }
  template <class T>
  static void operator delete[](void* p, T* t) {
    ++t->ad;
    std::free(p);
  }

  template <>
  void* operator new<InClassTag>(std::size_t sz, InClassTag* t) {
    t->n += 100;
    return std::malloc(sz ? sz : 1);
  }
  template <>
  void* operator new[]<InClassTag>(std::size_t sz, InClassTag* t) {
    t->an += 100;
    return std::malloc(sz ? sz : 1);
  }
  template <>
  void operator delete<InClassTag>(void* p, InClassTag* t) noexcept {
    t->d += 100;
    std::free(p);
  }
  template <>
  void operator delete[]<InClassTag>(void* p, InClassTag* t) {
    t->ad += 100;
    std::free(p);
  }
};

template void* C<int>::operator new<InstTag>(std::size_t, InstTag*);
template void* C<int>::template operator new[]<InstTag>(std::size_t, InstTag*);
template void C<int>::operator delete<InstTag>(void*, InstTag*) noexcept;
template void C<int>::template operator delete[]<InstTag>(void*, InstTag*);

template <>
template <>
void* C<int>::operator new<SpecTag>(std::size_t sz, SpecTag* t) {
  t->n += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
template <>
void* C<int>::operator new[]<SpecTag>(std::size_t sz, SpecTag* t) {
  t->an += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
template <>
void C<int>::operator delete<SpecTag>(void* p, SpecTag* t) noexcept {
  t->d += 10;
  std::free(p);
}
template <>
template <>
void C<int>::operator delete[]<SpecTag>(void* p, SpecTag* t) {
  t->ad += 10;
  std::free(p);
}

// ---- Usual deallocation check for global & derived-class delete ----

struct UsualGlobal {
  int v = 42;
};

int main() {
  // 1. Global explicit instantiation via throwing placement new / new[].
  InstTag gi;
  try {
    (void)new (&gi) ThrowGlobal();
  } catch (int) {
  }
  try {
    (void)new (&gi) ThrowGlobal[2];
  } catch (int) {
  }
  std::printf("global_inst %d %d %d %d\n", gi.n, gi.d, gi.an, gi.ad);

  // 2. Global explicit specialization via throwing placement new / new[].
  SpecTag gs;
  try {
    (void)new (&gs) ThrowGlobal();
  } catch (int) {
  }
  try {
    (void)new (&gs) ThrowGlobal[2];
  } catch (int) {
  }
  std::printf("global_spec %d %d %d %d\n", gs.n, gs.d, gs.an, gs.ad);

  // 3. Global qualified explicit instantiation (direct + placement).
  QualTag gq;
  void* p1 = ::operator new<QualTag>(8, &gq);
  ::operator delete<QualTag>(p1, &gq);
  void* p2 = ::operator new[]<QualTag>(16, &gq);
  ::operator delete[]<QualTag>(p2, &gq);
  try {
    (void)new (&gq) ThrowGlobal();
  } catch (int) {
  }
  try {
    (void)new (&gq) ThrowGlobal[2];
  } catch (int) {
  }
  std::printf("global_qual %d %d %d %d\n", gq.n, gq.d, gq.an, gq.ad);

  // 4. Class-scope explicit instantiation via throwing placement new / new[].
  InstTag ci;
  try {
    (void)new (&ci) SThrow();
  } catch (int) {
  }
  try {
    (void)new (&ci) SThrow[2];
  } catch (int) {
  }
  std::printf("class_inst %d %d %d %d\n", ci.n, ci.d, ci.an, ci.ad);

  // 5. Class-scope out-of-line explicit specialization.
  SpecTag cs;
  try {
    (void)new (&cs) SThrow();
  } catch (int) {
  }
  try {
    (void)new (&cs) SThrow[2];
  } catch (int) {
  }
  std::printf("class_spec %d %d %d %d\n", cs.n, cs.d, cs.an, cs.ad);

  // 6. Class-scope in-class explicit specialization.
  InClassTag cic;
  try {
    (void)new (&cic) SThrow();
  } catch (int) {
  }
  try {
    (void)new (&cic) SThrow[2];
  } catch (int) {
  }
  std::printf("class_inclass %d %d %d %d\n", cic.n, cic.d, cic.an, cic.ad);

  // 7. Class-template explicit instantiation.
  InstTag ti;
  void* q1 = C<int>::operator new<InstTag>(8, &ti);
  C<int>::operator delete<InstTag>(q1, &ti);
  void* q2 = C<int>::operator new[]<InstTag>(16, &ti);
  C<int>::operator delete[]<InstTag>(q2, &ti);
  std::printf("tmpl_inst %d %d %d %d\n", ti.n, ti.d, ti.an, ti.ad);

  // 8. Class-template out-of-line explicit specialization.
  SpecTag ts;
  void* q3 = C<int>::operator new<SpecTag>(8, &ts);
  C<int>::operator delete<SpecTag>(q3, &ts);
  void* q4 = C<int>::operator new[]<SpecTag>(16, &ts);
  C<int>::operator delete[]<SpecTag>(q4, &ts);
  std::printf("tmpl_spec %d %d %d %d\n", ts.n, ts.d, ts.an, ts.ad);

  // 9. Class-template in-class explicit specialization.
  InClassTag tic;
  void* q5 = C<int>::operator new<InClassTag>(8, &tic);
  C<int>::operator delete<InClassTag>(q5, &tic);
  void* q6 = C<int>::operator new[]<InClassTag>(16, &tic);
  C<int>::operator delete[]<InClassTag>(q6, &tic);
  std::printf("tmpl_inclass %d %d %d %d\n", tic.n, tic.d, tic.an, tic.ad);

  // 10. Usual `delete` and `delete[]` selection must remain unchanged.
  S* sp = new S();
  delete sp;
  S* sa = new S[2];
  delete[] sa;
  UsualGlobal* ug = new UsualGlobal();
  int ok_ug = (ug->v == 42) ? 1 : 0;
  delete ug;
  UsualGlobal* uga = new UsualGlobal[2];
  int ok_uga = (uga[1].v == 42) ? 1 : 0;
  delete[] uga;
  std::printf("usual_del %d %d %d %d\n", g_class_usual_del, g_class_usual_adel,
              ok_ug, ok_uga);
  return 0;
}
