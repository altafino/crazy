<script setup lang="ts">
import type { ToolSource, ToolStatus_Serialize } from "../bindings";

/** One row of the Environment Doctor's tool tables. An optional tool that is missing is a note, not a failure. */
defineProps<{ tool: ToolStatus_Serialize; optional?: boolean }>();

const SOURCES: Record<ToolSource, string> = {
  override: "override",
  shellPath: "shell PATH",
  guiPath: "GUI PATH",
  system: "system",
};
</script>

<template>
  <tr>
    <th scope="row">{{ tool.name }}</th>
    <template v-if="tool.state === 'installed'">
      <td><span class="badge ok">Installed</span></td>
      <td>{{ tool.version }}</td>
      <td class="mono path" :title="tool.path">{{ tool.path }}</td>
      <td>{{ SOURCES[tool.source] }}</td>
      <td></td>
    </template>
    <template v-else-if="tool.state === 'missing'">
      <td>
        <span v-if="optional" class="badge">Not installed</span>
        <span v-else class="badge danger">Missing</span>
      </td>
      <td></td><td></td><td></td>
      <td>{{ tool.hint }}</td>
    </template>
    <template v-else>
      <td><span class="badge warn">Misconfigured</span></td>
      <td></td>
      <td class="mono path" :title="tool.path ?? ''">{{ tool.path }}</td>
      <td></td>
      <td>{{ tool.reason }}</td>
    </template>
  </tr>
</template>
