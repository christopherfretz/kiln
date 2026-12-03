struct A {
  void f() {
    struct L { char c; int i; };
    static_assert(sizeof(L) == 8);
  }
}
#pragma pack(push, 2)
;
struct B { char c; int i; };
static_assert(sizeof(B) == 6);
#pragma pack(pop)
struct C {
  void f() {
#pragma pack(push, 1)
  }
} c_obj
#pragma pack(push, 4)
;
struct D { char c; long l; };
static_assert(sizeof(D) == 12);
#pragma pack(pop)
struct E { char c; int i; };
static_assert(sizeof(E) == 5);
#pragma pack(pop)
// nested class: between } and ; inside outer
struct N {
  struct In {
    void g() {
#pragma pack(push, 2)
    }
  }
#pragma pack(push, 1)
  ;
  struct X { char c; int i; };
};
static_assert(sizeof(N::X) == 5);
struct Y { char c; int i; };
static_assert(sizeof(Y) == 6);
#pragma pack(pop)
#pragma pack(pop)
