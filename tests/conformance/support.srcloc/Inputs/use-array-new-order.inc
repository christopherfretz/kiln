// The rows of use-array-new-order{,-pch,-module,-module-image}-run.cpp.
extern "C" int printf(const char *, ...);
#line 2000
int largeFirst() {
  return LargeMember{}.p[3].v * 1000 + large(3) * 100 + largeBefore() * 10 +
         Template<S<6>>{}.p[3].v;
}
#line 1000
int smallThen() {
  return LargeMember{}.p[1].v * 1000 + large(1) * 100 + LargeBefore{}.p[1].v * 10 +
         Template<S<6>>{}.p[1].v;
}
int smallFirst() {
  return SmallMember{}.p[1].v * 1000 + small(1) * 100 + smallBefore() * 10 +
         Template<S<7>>{}.p[1].v;
}
#line 2000
int largeThen() {
  return SmallMember{}.p[3].v * 1000 + small(3) * 100 + SmallBefore{}.p[3].v * 10 +
         Template<S<7>>{}.p[3].v;
}
#line 1000
int nestedSmall() { return SmallOuter{}.m.p[1].v * 10 + SmallOuter{}.r; }
#line 2000
int nestedLarge() { return SmallOuter{}.m.p[3].v * 10 + LargeOuter{}.r; }
int main() {
  printf("large, small %d %d\n", largeFirst(), smallThen());
  printf("small, large %d %d\n", smallFirst(), largeThen());
  printf("nested %d %d\n", nestedSmall(), nestedLarge());
}
