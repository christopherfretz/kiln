import cskfm;

int cskfm_other() {
  O<int>::I<int> a;
  O<int>::I<int> *p = &a;
  return p->kf() + p->inl() + a.nf() + a.sd;
}
