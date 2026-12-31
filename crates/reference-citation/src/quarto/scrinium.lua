-- Scrinium Bib 1. Public IDs are lowercase RFC 4648 base32, with no padding.
-- Normalize only citation nodes. Never resolve a reference by label.
function Cite(el)
  local changed = false
  for i, citation in ipairs(el.citations) do
    local id, label = citation.id:match("^(r[a-z2-7]+)%-%-(.*)$")
    if id and #id == 27 and id:match("[aeimquy4]$") then
      if label == "" or label:find("[%s%c%[%]{}|,;@]") then
        error("Invalid Scrinium citation label")
      end
      citation.id = id
      el.citations[i] = citation
      changed = true
    end
  end
  if changed then return el end
end
