<template lang="pug">
	el-dialog(:title="'参数 · ' + name" :visible.sync="show" width="1120px" append-to-body)
		.load-failed(v-if="failed")
			| 加载失败
			el-button(size="mini" @click="load") 重试
		el-table#grid.wide(
			:data="rows"
			border)
		//- 注释块
			el-input(v-model="x")
		p.
			纯文本 el-button(a="b")
		template(v-else)
			span: b= total
			+row(1, true)
</template>

<script>
export default { name: 'X' }
</script>
