export module be_noexp;

export namespace ns {
int use_hidden() {
  extern int hidden_w;
  return hidden_w;
}
} // namespace ns

namespace ns {
int hidden_w = 5;
}
