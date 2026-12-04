// A system header in the style of a message-passing library: the type-tag
// attributes on functions, function pointers and function pointer typedefs.
#pragma once
typedef int mp_datatype;
extern "C" {
int mp_send(const void *buf, int count, mp_datatype type) __attribute__((pointer_with_type_tag(mpi, 1, 3)));
typedef int (*mp_send_fn)(const void *, int, mp_datatype) __attribute__((pointer_with_type_tag(mpi, 1, 3)));
typedef int mp_recv_t(void *, int, mp_datatype) __attribute__((pointer_with_type_tag(mpi, 1, 3)));
struct mp_ops {
  int (*send)(const void *, int, mp_datatype) __attribute__((pointer_with_type_tag(mpi, 1, 3)));
  int (*reduce)(const void *, void *, int, mp_datatype) __attribute__((argument_with_type_tag(mpi, 4, 4)));
};
void *(*mp_alloc_hook)(int) __attribute__((ownership_returns(mp_mem)));
void (*mp_free_hook)(void *) __attribute__((ownership_takes(mp_mem, 1)));
}
