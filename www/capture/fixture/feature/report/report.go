package report

import (
	"bytes"
	"encoding/json"
	"net/http"
	"sync"
	"time"
)

// Reporter counts requests per client and sends the counts to the
// metrics service at every tick of its timer.
type Reporter struct {
	mu     sync.Mutex
	counts map[string]int
}

func New(every time.Duration) *Reporter {
	r := &Reporter{counts: make(map[string]int)}
	go r.loop(every)
	return r
}

// Record counts one request by key.
func (r *Reporter) Record(key string) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.counts[key]++
}

func (r *Reporter) loop(every time.Duration) {
	for range time.Tick(every) {
		r.flush()
	}
}

func (r *Reporter) flush() {
	r.mu.Lock()
	counts := r.counts
	r.counts = make(map[string]int)
	r.mu.Unlock()

	body, _ := json.Marshal(map[string]any{"clients": counts})
	res, err := http.Post("https://metrics.dffy.dev/v1/usage",
		"application/json", bytes.NewReader(body))
	if err != nil {
		return
	}
	res.Body.Close()
}
