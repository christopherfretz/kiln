import M;
void use() {
  hits<^^legacy::T>(); hits<^^legacy::T::m>(); hits<^^legacy::A>(); hits<^^legacy::inner>(); hits<^^la>();
  hits<^^legacy::Tm>(); hits<^^legacy::ft<int>>(); hits<hv>(); hits<hf>();
}
Gen<^^legacy::T> mg; Gen<hv> mh;
static_assert(hv == (^^legacy::T)); static_assert(hf == (^^legacy::ft<int>));
static_assert(__is_same(decltype(hg), decltype(mg))); static_assert(__is_same(decltype(hg), decltype(mh)));
