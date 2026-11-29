// [iterator.traits], [temp.spec.partial.match]: libstdc++ 14 forward-declares
// `template<typename _Tp> requires is_object_v<_Tp> struct iterator_traits<_Tp*>;`
// in `<bits/iterator_concepts.h>` and defines it in `<bits/stl_iterator_base_types.h>`.
// Verify that pointer-to-object selects the constrained partial specialization
// and pointer-to-function does not.
//@ std: c++20
//@ expect: compile-ok
#include <iterator>
#include <type_traits>

static_assert(std::is_same_v<
    std::iterator_traits<int*>::iterator_concept,
    std::contiguous_iterator_tag>);

template <class T>
concept has_iterator_category = requires {
  typename std::iterator_traits<T>::iterator_category;
};
template <class T>
concept has_iterator_concept = requires {
  typename std::iterator_traits<T>::iterator_concept;
};

static_assert(has_iterator_category<int*>);
static_assert(has_iterator_concept<int*>);
static_assert(!has_iterator_category<void (*)()>);
static_assert(!has_iterator_concept<void (*)()>);
