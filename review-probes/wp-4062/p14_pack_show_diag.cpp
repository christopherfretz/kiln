struct O {
  void f() {
#pragma pack(push, 2)
#pragma pack(show)
  }
#pragma pack(show)
  void g() {
#pragma pack(pop)
#pragma pack(pop)
  }
};
#pragma pack(show)
