#pragma once
struct H {
  void f() {
#pragma pack(push, 2)
#pragma GCC visibility push(hidden)
  }
  struct I { char c; int i; };
};
