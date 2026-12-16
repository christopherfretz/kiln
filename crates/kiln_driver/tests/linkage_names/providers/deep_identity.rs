//! WP-5387. Byte-for-byte `nm` parity between `kiln` and `clang++` (compat 19
//! and 22) for deeply nested template instantiations (depths 30, 60, 200) and
//! `zippy::begin_impl` / `end_impl` builtin-template member signatures.

use kiln_driver::front_end::{FrontEndOptions, run_front_end};

use super::{attributed_linkage_names, objects, scratch};

fn check_certified_nm_parity(label: &str, src: &str, required_suffixes: &[&str]) {
    let dir = scratch::scratch(&format!("abi-deep-id-{label}"));
    let path = dir.join("unit.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.static_init_facts = true;
        let args = [
            "-fsyntax-only".into(),
            "-std=c++20".into(),
            format!("-fclang-compat={compat}"),
            path.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let tu = attributed_linkage_names(fe, None);
            assert!(
                tu.undetermined().is_empty(),
                "{label} compat={compat}: unexpected undetermined {:?}",
                tu.undetermined()
            );
            let emitted = objects(&path, compat, &tu);
            for suffix in required_suffixes {
                let ent = tu
                    .entities
                    .iter()
                    .find(|e| e.qualified_name.ends_with(suffix))
                    .unwrap_or_else(|| panic!("{label} compat={compat}: missing {suffix}"));
                assert!(ent.key.is_some(), "{label} compat={compat}: missing key for {suffix}");
                let syms = ent.symbols.as_ref().expect("certified symbols");
                assert!(!syms.is_empty());
                for sym in syms {
                    assert!(
                        emitted.get(sym.name.as_ref()).is_some_and(|b| *b != 'U'),
                        "{label} compat={compat}: certified symbol {} missing from nm",
                        sym.name
                    );
                }
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{label} compat={compat}: {:?}", report.first_error);
        report.value.unwrap();
    }
}

#[test]
fn deep_nest_and_zippy_builtin_template_nm_parity() {
    for depth in [30usize, 60, 200] {
        let src = format!(
            "namespace fixed {{
               template <typename T> struct Box {{ int f() {{ return 1; }} }};
               template <int N, typename T> struct Nest {{ using type = typename Nest<N - 1, Box<T>>::type; }};
               template <typename T> struct Nest<0, T> {{ using type = T; }};
             }}
             namespace legacy {{ struct Tag {{}}; int ok = 1; }}
             int use() {{
               fixed::Nest<{depth}, int>::type a;
               fixed::Nest<{depth}, legacy::Tag>::type b;
               return a.f() + b.f() + legacy::ok;
             }}"
        );
        check_certified_nm_parity(&format!("nest-{depth}"), &src, &["::f"]);
    }

    let zippy_src = "\
namespace seq {
  template <typename T, T... Ns> struct IntSeq {};
  template <unsigned long... Ns> using IdxSeq = IntSeq<unsigned long, Ns...>;
  template <typename... Ts>
  using IdxSeqFor = __make_integer_seq<IntSeq, unsigned long, sizeof...(Ts)>;
}
namespace fixed {
  template <typename... Ts> struct Tuple {};
  template <unsigned long I, typename T> struct TupleElem;
  template <typename H, typename... Tail> struct TupleElem<0, Tuple<H, Tail...>> { using type = H; };
  template <unsigned long I, typename H, typename... Tail>
  struct TupleElem<I, Tuple<H, Tail...>> : TupleElem<I - 1, Tuple<Tail...>> {};
  template <unsigned long I, typename... Ts>
  typename TupleElem<I, Tuple<Ts...>>::type &get_elem(Tuple<Ts...> &);
  template <unsigned long I, typename... Ts>
  const typename TupleElem<I, Tuple<Ts...>>::type &get_elem(const Tuple<Ts...> &);
  template <typename T> struct Range {
    T *p;
    T *begin() { return p; }
    T *end() { return p; }
    const T *begin() const { return p; }
    const T *end() const { return p; }
  };
  template <typename... Iters> struct zip_shortest {
    Tuple<Iters...> iters;
    zip_shortest(Iters...) {}
  };
  template <template <typename...> class ItType, typename TupleStorage, typename Seq>
  struct ZippyIter;
  template <template <typename...> class ItType, typename... Args, unsigned long... Ns>
  struct ZippyIter<ItType, Tuple<Args...>, seq::IdxSeq<Ns...>> {
    using type = ItType<decltype(get_elem<Ns>(*(Tuple<Args...> *)0).begin())...>;
  };
  template <template <typename...> class ItType, typename... Args, unsigned long... Ns>
  struct ZippyIter<ItType, const Tuple<Args...>, seq::IdxSeq<Ns...>> {
    using type = ItType<decltype(get_elem<Ns>(*(const Tuple<Args...> *)0).begin())...>;
  };
  template <template <typename...> class ItType, typename... Args>
  class zippy {
    Tuple<Args...> storage;
    using IndexSequence = seq::IdxSeqFor<Args...>;
  public:
    using iterator = typename ZippyIter<ItType, decltype(storage), IndexSequence>::type;
    using const_iterator = typename ZippyIter<ItType, const decltype(storage), IndexSequence>::type;
    iterator begin() { return begin_impl(IndexSequence{}); }
    const_iterator begin() const { return begin_impl(IndexSequence{}); }
    iterator end() { return end_impl(IndexSequence{}); }
    const_iterator end() const { return end_impl(IndexSequence{}); }
  private:
    template <unsigned long... Ns>
    iterator begin_impl(seq::IdxSeq<Ns...>) { return iterator(get_elem<Ns>(storage).begin()...); }
    template <unsigned long... Ns>
    const_iterator begin_impl(seq::IdxSeq<Ns...>) const { return const_iterator(get_elem<Ns>(storage).begin()...); }
    template <unsigned long... Ns>
    iterator end_impl(seq::IdxSeq<Ns...>) { return iterator(get_elem<Ns>(storage).end()...); }
    template <unsigned long... Ns>
    const_iterator end_impl(seq::IdxSeq<Ns...>) const { return const_iterator(get_elem<Ns>(storage).end()...); }
  };
}
namespace other { struct Item {}; }
int use_zippy(fixed::Range<other::Item> &a, fixed::Range<other::Item> &b) {
  fixed::zippy<fixed::zip_shortest, fixed::Range<other::Item> &, fixed::Range<other::Item> &> z;
  const auto &cz = z;
  (void)z.begin();
  (void)cz.begin();
  (void)z.end();
  (void)cz.end();
  return 0;
}
";
    check_certified_nm_parity("zippy-impl", zippy_src, &["::begin_impl", "::end_impl"]);
}
