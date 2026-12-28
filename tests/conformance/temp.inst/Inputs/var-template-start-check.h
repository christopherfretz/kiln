// The instantiations of var-template-start-forms.h, and which variables
// started: each of `on` once, none of `off`.
off::ClassUsed<int> off_object;
int off_calls = off::lambda() + off::discarded_lambda() + off::discarded_local_class<int>();
on::Initializer<int> on_object;
Addresses on_addresses = on::address<int>();
int on_calls = on::lambda() + on::kept_lambda<int>() + on::global_lambda(1) + on::function<int>() + on::Class<int>().member() +
               on::ClassUsed<int>().member() + on::local_class<int>() + on::kept_local_class<int>() + on::nested_lambda<int>() +
               on::Plain().member<int>() + on::reference<int>() + on::copy<int>();
int main() {
  for (int kind = 0; kind < 3; ++kind)
    for (int form = 1; form <= 14; ++form) {
      if (started[kind][form] != 0) return 100 + kind * 20 + form;
      if (started[kind][form + 20] != 1) return 1 + kind * 20 + form;
    }
}
