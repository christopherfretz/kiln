namespace legacy {
struct NM {
  NM() = default;
  NM(const NM&) = default;
  NM(NM&&);
  NM& operator=(const NM&) = default;
  NM& operator=(NM&&);
  int v;
};
struct W { struct { union { NM a; int x; }; int y; }; };
int take(W w);
int g(W *p) { return take(static_cast<W&&>(*p)); }
void use(W &p, W &q) { W r = static_cast<W&&>(p); q = static_cast<W&&>(r); }
}
