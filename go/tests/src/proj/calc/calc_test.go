package calc

import (
	"errors"
	"fmt"
	"testing"
)

func TestAdd(t *testing.T) {
	for _, c := range []struct{ a, b, want int }{{1, 2, 3}, {-1, 1, 0}, {0, 0, 0}} {
		if got := Add(c.a, c.b); got != c.want {
			t.Errorf("Add(%d, %d) = %d, want %d", c.a, c.b, got, c.want)
		}
	}
}

func TestDiv(t *testing.T) {
	t.Parallel()
	if _, err := Div(1, 0); !errors.Is(err, ErrDivByZero) {
		t.Fatal(err)
	}
	t.Run("exact", func(t *testing.T) {
		if q, _ := Div(9, 3); q != 3 {
			t.Fatal(q)
		}
	})
}

func ExampleAdd() {
	fmt.Println(Add(40, 2))
	// Output: 42
}

func FuzzAdd(f *testing.F) {
	f.Add(1, 2)
	f.Add(-5, 5)
	f.Fuzz(func(t *testing.T, a, b int) {
		if Add(a, b) != Add(b, a) {
			t.Fatal("not commutative")
		}
	})
}

func BenchmarkFib(b *testing.B) {
	for b.Loop() {
		Fib(15)
	}
}
