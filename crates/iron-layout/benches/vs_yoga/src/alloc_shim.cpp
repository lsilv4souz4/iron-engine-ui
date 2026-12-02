// Routes Yoga's allocations (C++ `new` and `delete`) through the Rust
// allocator of the benchmark, so the memory report counts them the same
// way as the allocations of the Rust engines.

#include <cstddef>
#include <new>

extern "C" void* iron_bench_alloc(std::size_t size, std::size_t align);
extern "C" void iron_bench_free(void* pointer);

static const std::size_t kAlign = alignof(std::max_align_t);

void* operator new(std::size_t size) { return iron_bench_alloc(size, kAlign); }
void* operator new[](std::size_t size) { return iron_bench_alloc(size, kAlign); }
void* operator new(std::size_t size, std::align_val_t align) {
  return iron_bench_alloc(size, static_cast<std::size_t>(align));
}
void* operator new[](std::size_t size, std::align_val_t align) {
  return iron_bench_alloc(size, static_cast<std::size_t>(align));
}

void operator delete(void* pointer) noexcept { iron_bench_free(pointer); }
void operator delete[](void* pointer) noexcept { iron_bench_free(pointer); }
void operator delete(void* pointer, std::size_t) noexcept { iron_bench_free(pointer); }
void operator delete[](void* pointer, std::size_t) noexcept { iron_bench_free(pointer); }
void operator delete(void* pointer, std::align_val_t) noexcept { iron_bench_free(pointer); }
void operator delete[](void* pointer, std::align_val_t) noexcept { iron_bench_free(pointer); }
void operator delete(void* pointer, std::size_t, std::align_val_t) noexcept {
  iron_bench_free(pointer);
}
void operator delete[](void* pointer, std::size_t, std::align_val_t) noexcept {
  iron_bench_free(pointer);
}
