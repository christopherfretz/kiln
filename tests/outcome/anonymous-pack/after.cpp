#pragma pack(push, 1)
struct E {
  union { struct { char tag; int value; }; long raw; };
};
int f(E &e) { return e.value; }
#pragma pack(pop)
